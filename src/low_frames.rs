use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write,
};

struct Frame {
    id: u64,
    ms: f64,
    unix_ms: Option<f64>,
}
type PerFrameStages = BTreeMap<u64, Vec<(String, f64, Option<f64>)>>;

#[derive(Default)]
struct Scene {
    frames: Vec<Frame>,
    stages: PerFrameStages,
}

pub fn analyze(source: &str, fps: f64, context: usize, limit: usize) -> Result<String, String> {
    let mut rows = source.trim_start_matches('\u{feff}').lines();
    let cols: Vec<_> = rows
        .next()
        .ok_or("empty frame capture")?
        .split(',')
        .collect();
    let required = |name| {
        cols.iter()
            .position(|c| *c == name)
            .ok_or_else(|| format!("missing {name} column"))
    };
    let (scene, id, stage, cpu) = (
        required("scene")?,
        required("frame")?,
        required("stage")?,
        required("cpu_ns")?,
    );
    let gpu = cols.iter().position(|&c| c == "gpu_ns");
    let clock = cols
        .iter()
        .position(|&c| c == "elapsed_ns")
        .zip(cols.iter().position(|&c| c == "capture_start_unix_ms"));
    let mut scenes: BTreeMap<&str, Scene> = BTreeMap::new();
    for (i, row) in rows.enumerate().filter(|(_, row)| !row.trim().is_empty()) {
        let cells: Vec<_> = row.split(',').collect();
        let invalid = || format!("invalid frame capture row {}", i + 2);
        if cells.len() != cols.len() || cells[scene].is_empty() || cells[stage].is_empty() {
            return Err(invalid());
        }
        let frame: u64 = cells[id].parse().map_err(|_| invalid())?;
        let ns: u64 = cells[cpu].parse().map_err(|_| invalid())?;
        let ms = ns as f64 / 1_000_000.;
        let data = scenes.entry(cells[scene]).or_default();
        if cells[stage] == "FrameStartInterval" {
            if ns == 0 {
                return Err(invalid());
            }
            let unix_ms = clock
                .map(|(elapsed, epoch)| -> Result<f64, String> {
                    let ns: u64 = cells[elapsed].parse().map_err(|_| invalid())?;
                    let epoch: u64 = cells[epoch].parse().map_err(|_| invalid())?;
                    Ok(epoch as f64 + ns as f64 / 1_000_000.)
                })
                .transpose()?;
            data.frames.push(Frame {
                id: frame,
                ms,
                unix_ms,
            });
        } else {
            let gpu_ms = gpu
                .map(|j| cells[j].parse::<i64>().map_err(|_| invalid()))
                .transpose()?
                .filter(|&ns| ns >= 0)
                .map(|ns| ns as f64 / 1_000_000.);
            data.stages
                .entry(frame)
                .or_default()
                .push((cells[stage].into(), ms, gpu_ms));
        }
    }
    let budget = 1000. / fps;
    let mut out = format!(
        "# Momentary low frames\n\nTarget: {fps} FPS ({budget:.3} ms). Input is render start-to-start, not displayed FPS. A gap ending at frame N primarily covers work after frame N-1. Nearby CPU/GPU stages are clues, not causal attribution; GPU queries may overlap.\n"
    );
    let mut any = false;
    for (name, data) in &mut scenes {
        if data.frames.is_empty() {
            continue;
        }
        any = true;
        data.frames.sort_unstable_by_key(|f| f.id);
        if data.frames.windows(2).any(|p| p[0].id == p[1].id) {
            return Err(format!("duplicate frame interval in {name}"));
        }
        let mut sorted: Vec<_> = data.frames.iter().map(|f| f.ms).collect();
        sorted.sort_unstable_by(f64::total_cmp);
        let n = sorted.len();
        let pct = |f: f64| sorted[((n as f64 * f).ceil() as usize).clamp(1, n) - 1];
        let low = |d| {
            let k = n.div_ceil(d);
            1000. * k as f64 / sorted[n - k..].iter().sum::<f64>()
        };
        let _ = writeln!(
            out,
            "\n## {}\n\n{n} frames; P50 {:.3}, P95 {:.3}, P99 {:.3}, max {:.3} ms. 1% low {:.2} FPS; 0.1% low {:.2} FPS (inverse mean of slowest tail; {} / {} samples).",
            crate::clean(name),
            pct(0.5),
            pct(0.95),
            pct(0.99),
            sorted[n - 1],
            low(100),
            low(1000),
            n.div_ceil(100),
            n.div_ceil(1000)
        );
        let mut recent = VecDeque::with_capacity(31);
        let mut ordered = Vec::with_capacity(31);
        let mut candidates = Vec::new();
        let (mut over, mut spikes, mut run, mut longest) = (0, 0, 0, 0);
        for (i, f) in data.frames.iter().enumerate() {
            if i > 0 && data.frames[i - 1].id.checked_add(1) != Some(f.id) {
                recent.clear();
                run = 0;
            }
            let local = if recent.len() >= 8 {
                ordered.clear();
                ordered.extend(recent.iter().copied());
                ordered.sort_unstable_by(f64::total_cmp);
                let m = ordered.len() / 2;
                Some((ordered[m] + ordered[(ordered.len() - 1) / 2]) * 0.5)
            } else {
                None
            };
            let absolute = f.ms > budget;
            let spike = local.is_some_and(|m| f.ms >= (m * 2.).max(m + 4.));
            if absolute {
                over += 1;
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
            if spike {
                spikes += 1;
            }
            if spike || absolute {
                candidates.push((i, local, spike));
            }
            if recent.len() == 31 {
                recent.pop_front();
            }
            recent.push_back(f.ms);
        }
        let _ = writeln!(
            out,
            "\nOver budget: {over}/{n}; longest contiguous run: {longest}; local spikes: {spikes} (at least 2x the prior median and at least 4 ms higher; 8-31 previous contiguous frames)."
        );
        candidates.sort_unstable_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| data.frames[b.0].ms.total_cmp(&data.frames[a.0].ms))
                .then(a.0.cmp(&b.0))
        });
        let mut chosen: Vec<u64> = Vec::new();
        for (i, base, spike) in candidates {
            let f = &data.frames[i];
            if chosen.len() == limit {
                break;
            }
            if chosen.iter().any(|id| id.abs_diff(f.id) <= context as u64) {
                continue;
            }
            chosen.push(f.id);
            let baseline = base.map_or_else(|| "n/a".into(), |m| format!("{m:.3} ms"));
            let reason = if spike { "local spike" } else { "over budget" };
            let time = f
                .unix_ms
                .map_or_else(String::new, |ms| format!("; ended at Unix {ms:.3} ms"));
            let _ = writeln!(
                out,
                "\n### Frame {}: {:.3} ms ({reason}; prior median {baseline}{time})\n\n| Frame | Interval ms | Render tick ms | Largest CPU stage | Largest GPU stage |\n|---:|---:|---:|---|---|",
                f.id, f.ms
            );
            for u in &data.frames[i.saturating_sub(context)..(i + context + 1).min(n)] {
                if u.id.abs_diff(f.id) > context as u64 {
                    continue;
                }
                let stages = data.stages.get(&u.id).into_iter().flatten();
                let render_tick = stages
                    .clone()
                    .find(|(s, _, _)| s == "RenderTick")
                    .map_or_else(|| "-".into(), |(_, v, _)| format!("{v:.3}"));
                let cpu = stages
                    .clone()
                    .filter(|(s, _, _)| s != "RenderTick")
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or_else(
                        || "-".into(),
                        |(s, v, _)| format!("{} {v:.3} ms", crate::clean(s)),
                    );
                let gpu = stages
                    .filter_map(|(s, _, v)| v.map(|v| (s, v)))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or_else(
                        || "-".into(),
                        |(s, v)| format!("{} {v:.3} ms", crate::clean(s)),
                    );
                let _ = writeln!(
                    out,
                    "| {} | {:.3} | {render_tick} | {cpu} | {gpu} |",
                    u.id, u.ms
                );
            }
        }
    }
    if !any {
        return Err("no FrameStartInterval samples".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_single_sub_budget_spike_with_context() {
        let mut csv = "scene,frame,stage,cpu_ns,gpu_ns\n".to_owned();
        for i in 1..=12 {
            let ns = if i == 10 { 15_000_000 } else { 5_000_000 };
            writeln!(csv, "near,{i},FrameStartInterval,{ns},-1").unwrap();
        }
        csv.push_str("near,9,Refraction,4000000,12000000\n");
        let report = analyze(&csv, 60., 2, 5).unwrap();
        assert!(report.contains("Frame 10: 15.000 ms (local spike"));
        assert!(report.contains("| 9 | 5.000 | - | Refraction 4.000 ms | Refraction 12.000 ms |"));
        assert!(report.contains("Over budget: 0/12"));
    }
    #[test]
    fn rejects_duplicates_and_does_not_bridge_holes() {
        let mut csv = "scene,frame,stage,cpu_ns\n".to_owned();
        for frame in 1..=8 {
            writeln!(csv, "a,{frame},FrameStartInterval,1000000").unwrap();
        }
        csv.push_str("a,10,FrameStartInterval,10000000\n");
        assert!(
            analyze(&csv, 60., 3, 5)
                .unwrap()
                .contains("local spikes: 0")
        );
        csv.push_str("a,10,FrameStartInterval,10000000\n");
        assert!(analyze(&csv, 60., 3, 5).unwrap_err().contains("duplicate"));
    }
}
