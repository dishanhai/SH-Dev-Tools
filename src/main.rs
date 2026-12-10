mod fat;
mod gpu;
#[cfg(windows)]
mod gpu_pressure;
mod low_frames;
mod motion;
mod presentmon;
#[cfg(windows)]
mod stress;
mod telemetry;
mod ticks;

use gpu::{Kind, Metrics, median, p95};
use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path, process::ExitCode};

const HELP: &str = "sh-render-profiler
  report [--gpu FILE] [--presentmon CSV] [--pid N] [--telemetry CSV] [--ticks JSONL] [--motion-events JSONL] [--baseline FILE] [--fat-report JSON] [--fps N] [--out FILE]
  profile --capture-dir NEW_DIR [--fat EXE] [--project DIR] [--duration SECS] [--interval-ms N] [--nvidia-smi EXE] [--fps N] -- COMMAND [ARGS...]
  stress --capture-dir NEW_DIR [--seconds N] [--memory-mib N] [--cpu-percent N] [--cpu-workers N] [--gpu-duty N] -- COMMAND [ARGS...]
  motion --events JSONL [--fps N] [--out FILE] [--json-out FILE] [--gate fail|complete]
  low-frames --frames CSV [--fps N] [--context N] [--limit N] [--out FILE]
  sample --seconds N --out FILE [--interval-ms N] [--nvidia-smi EXE]

GPU input: scene,metric,kind,ms CSV, or a supported GTSH probe log.
profile launches FAT once and preserves its JSON. Set the workload to write GPU CSV to
the SH_RENDER_GPU_CSV environment variable path for a combined report.
An installed SHDT Forge recorder uses SH_TICK_JSONL for server tick capture.
Motion adapters can write SH_MOTION_JSONL (see examples/motion.jsonl).
";

fn arguments(items: &[String], allowed: &[&str]) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for chunk in items.chunks(2) {
        let key = chunk[0].as_str();
        if !allowed.contains(&key) {
            return Err(format!("unknown option: {key}"));
        }
        if chunk.len() < 2 || chunk[1].starts_with("--") {
            return Err(format!("missing value for {key}"));
        }
        if out.insert(key.into(), chunk[1].clone()).is_some() {
            return Err(format!("duplicate option: {key}"));
        }
    }
    Ok(out)
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn gpu_input(path: &str) -> Result<(Metrics, usize), String> {
    let raw = read(path)?;
    // Some Windows driver's log lines use a legacy codepage; probe markers themselves are ASCII.
    gpu::parse(&String::from_utf8_lossy(&raw)).map_err(|e| format!("{path}: {e}"))
}

fn clean(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n', '\t'], " ")
}

fn render(
    metrics: &Metrics,
    previous: Option<&Metrics>,
    cpu: Option<&[fat::Hotspot]>,
    fps: f64,
) -> String {
    let budget = 1000. / fps;
    let mut out = format!(
        "# Render performance\n\nTarget: {fps} FPS ({budget:.3} ms/frame). Budget checks use raw GPU frame timings and separate present/display interval checks.\n"
    );
    if let Some(cpu) = cpu {
        out.push_str("\n## CPU hotspots (Fast Anything)\n\n");
        out.push_str("FAT sample shares may overlap. GPU readback or driver waits can appear here; high share alone does not identify a CPU bottleneck.\n");
        for h in cpu.iter().take(20) {
            let _ = writeln!(
                out,
                "- {:.1}% {} {}",
                h.share * 100.,
                clean(&h.id),
                clean(&h.note)
            );
        }
        if cpu.is_empty() {
            out.push_str("\nNo hotspots reported by FAT.\n");
        }
    }
    out.push_str(&details(metrics, budget));
    out.push_str("\n## GPU timings\n\nRaw rows show sample median/p95. Probe summaries may already be averages or medians; their p95 is not inferred. Pass times may overlap and are not added.\n\n");
    out.push_str("| Scene | Metric | Kind | n | Median ms | P95 ms | Over budget | Baseline Δ ms |\n| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |\n");
    for ((scene, metric, kind), series) in metrics {
        if matches!(kind, Kind::Present | Kind::Display) {
            continue;
        }
        let samples = &series.samples;
        let mid = median(samples);
        let tail = if matches!(kind, Kind::Summary | Kind::StageSummary) {
            "—".into()
        } else {
            format!("{:.3}", p95(samples))
        };
        let overs = if *kind == Kind::Frame {
            format!(
                "{}/{}",
                samples.iter().filter(|x| **x > budget).count(),
                samples.len()
            )
        } else {
            "—".into()
        };
        let key = (scene.clone(), metric.clone(), *kind);
        let delta = previous
            .and_then(|base| base.get(&key))
            .map(|base| format!("{:+.3}", mid - median(&base.samples)))
            .unwrap_or_else(|| "—".into());
        let _ = writeln!(
            out,
            "| {} | {} | {kind:?} | {} | {mid:.3} | {tail} | {overs} | {delta} |",
            clean(scene),
            clean(metric),
            samples.len()
        );
    }
    if let Some(base) = previous {
        let matched = metrics.keys().filter(|key| base.contains_key(*key)).count();
        let _ = writeln!(
            out,
            "\nBaseline matching: {matched}/{} current series matched. A match uses the same scene, metric and kind. Use identical hardware, resolution and workload.",
            metrics.len()
        );
    }
    out
}

fn report(items: &[String]) -> Result<(), String> {
    let opts = arguments(
        items,
        &[
            "--gpu",
            "--baseline",
            "--fat-report",
            "--fps",
            "--out",
            "--presentmon",
            "--pid",
            "--telemetry",
            "--ticks",
            "--motion-events",
        ],
    )?;
    if !opts.contains_key("--gpu")
        && !opts.contains_key("--presentmon")
        && !opts.contains_key("--telemetry")
        && !opts.contains_key("--ticks")
        && !opts.contains_key("--motion-events")
    {
        return Err(
            "report needs --gpu, --presentmon, --telemetry, --ticks or --motion-events".into(),
        );
    }
    let (mut metrics, skipped) = opts
        .get("--gpu")
        .map(|p| gpu_input(p))
        .transpose()?
        .unwrap_or_default();
    let pid = opts
        .get("--pid")
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| "--pid must be a process ID")?;
    if let Some(path) = opts.get("--presentmon") {
        presentmon::import(&String::from_utf8_lossy(&read(path)?), pid, &mut metrics)?;
    } else if pid.is_some() {
        return Err("--pid requires --presentmon".into());
    }
    let previous = opts
        .get("--baseline")
        .map(|p| gpu_input(p).map(|r| r.0))
        .transpose()?;
    let cpu = opts
        .get("--fat-report")
        .map(|p| read(p).and_then(|b| fat::parse(&b)))
        .transpose()?;
    let fps = target_fps(&opts)?;
    if skipped > 0 {
        eprintln!("Skipped {skipped} non-timing log lines.");
    }
    let mut markdown = render(&metrics, previous.as_ref(), cpu.as_deref(), fps);
    if let Some(path) = opts.get("--telemetry") {
        markdown.push_str(&telemetry_input(Path::new(path))?);
    }
    if let Some(path) = opts.get("--ticks") {
        markdown.push_str(&ticks::file(Path::new(path))?);
    }
    if let Some(path) = opts.get("--motion-events") {
        markdown.push('\n');
        markdown.push_str(&motion::file(Path::new(path), fps)?.markdown);
    }
    if let Some(out) = opts.get("--out") {
        write_new(Path::new(out), markdown.as_bytes())?;
    } else {
        print!("{markdown}");
    }
    Ok(())
}

fn target_fps(opts: &BTreeMap<String, String>) -> Result<f64, String> {
    opts.get("--fps")
        .map(String::as_str)
        .unwrap_or("60")
        .parse::<f64>()
        .ok()
        .filter(|fps| fps.is_finite() && *fps > 0. && (1000. / fps).is_finite())
        .ok_or_else(|| "--fps must be a positive finite number".into())
}

fn motion_report(items: &[String]) -> Result<(), String> {
    let opts = arguments(
        items,
        &["--events", "--fps", "--out", "--json-out", "--gate"],
    )?;
    let gate = match opts.get("--gate").map(String::as_str) {
        None => None,
        Some(g @ ("fail" | "complete")) => Some(g),
        _ => return Err("--gate must be fail or complete".into()),
    };
    let path = opts.get("--events").ok_or("motion needs --events JSONL")?;
    let result = motion::file(Path::new(path), target_fps(&opts)?)?;
    if let Some(file) = opts.get("--json-out") {
        let bytes = serde_json::to_vec_pretty(&result.data).map_err(|e| e.to_string())?;
        write_new(Path::new(file), &bytes)?;
    }
    if let Some(file) = opts.get("--out") {
        write_new(Path::new(file), result.markdown.as_bytes())?;
    } else {
        print!("{}", result.markdown);
    }
    if let Some(gate) = gate
        && (result.failures > 0 || (gate == "complete" && result.incomplete > 0))
    {
        return Err(format!(
            "motion gate {gate}: {} failures, {} coverage or observation gaps",
            result.failures, result.incomplete
        ));
    }
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn low_frames(items: &[String]) -> Result<(), String> {
    let opts = arguments(
        items,
        &["--frames", "--fps", "--context", "--limit", "--out"],
    )?;
    let path = opts
        .get("--frames")
        .ok_or("low-frames needs --frames CSV")?;
    let value = |key: &str, default: usize, max: usize| -> Result<usize, String> {
        let n = opts
            .get(key)
            .map(|v| v.parse::<usize>())
            .transpose()
            .map_err(|_| format!("{key} must be an integer"))?
            .unwrap_or(default);
        if n == 0 || n > max {
            return Err(format!("{key} must be 1-{max}"));
        }
        Ok(n)
    };
    let fps = target_fps(&opts)?;
    let raw = read(path)?;
    let out = low_frames::analyze(
        &String::from_utf8_lossy(&raw),
        fps,
        value("--context", 3, 30)?,
        value("--limit", 20, 100)?,
    )?;
    if let Some(file) = opts.get("--out") {
        write_new(Path::new(file), out.as_bytes())?;
    } else {
        print!("{out}");
    }
    Ok(())
}

fn profile(items: &[String]) -> Result<(), String> {
    let pos = items
        .iter()
        .position(|s| s == "--")
        .ok_or("profile needs -- COMMAND")?;
    let (opts, command) = (&items[..pos], &items[pos + 1..]);
    if command.is_empty() {
        return Err("profile needs -- COMMAND".into());
    }
    let opts = arguments(
        opts,
        &[
            "--capture-dir",
            "--fat",
            "--project",
            "--duration",
            "--interval-ms",
            "--fps",
            "--nvidia-smi",
        ],
    )?;
    let fps = target_fps(&opts)?;
    let sample_interval = interval(opts.get("--interval-ms"))?;
    let dir = Path::new(
        opts.get("--capture-dir")
            .ok_or("profile needs --capture-dir NEW_DIR")?,
    );
    let project = opts.get("--project").map(String::as_str).unwrap_or(".");
    if !Path::new(project).is_dir() {
        return Err(format!("project folder not found: {project}"));
    }
    fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dir = fs::canonicalize(dir).map_err(|e| e.to_string())?;
    let report_path = dir.join("fat.json");
    let csv = dir.join("gpu.csv");
    let tick_capture = dir.join("ticks.jsonl");
    let motion_capture = dir.join("motion.jsonl");
    let exe = opts
        .get("--fat")
        .map(String::as_str)
        .unwrap_or("fast-anything");
    let duration = opts.get("--duration").map(String::as_str);
    let telemetry_path = dir.join("telemetry.csv");
    let sampler =
        telemetry::Sampler::start(telemetry_path.clone(), sensor_exe(&opts), sample_interval);
    let cpu = fat::capture(
        exe,
        project,
        duration,
        command,
        &report_path,
        [&csv, &tick_capture, &motion_capture],
    );
    let sensor = sampler
        .finish()
        .and_then(|_| telemetry_input(&telemetry_path));
    if let Err(e) = &sensor {
        eprintln!("GPU telemetry unavailable or incomplete: {e}");
    }
    let cpu = cpu?;
    println!(
        "FAT capture: {} ({} hotspots)",
        report_path.display(),
        cpu.len()
    );
    let metrics = if csv.is_file() {
        gpu_input(csv.to_str().ok_or("GPU CSV path is not UTF-8")?)?.0
    } else {
        println!(
            "No render timings emitted. Use report --gpu FILE or --presentmon CSV to add timings."
        );
        Metrics::new()
    };
    let mut markdown = render(&metrics, None, Some(&cpu), fps);
    match sensor {
        Ok(data) => markdown.push_str(&data),
        Err(_) => markdown.push_str("\nGPU telemetry unavailable or incomplete in this capture.\n"),
    }
    if tick_capture.is_file() {
        match ticks::file(&tick_capture) {
            Ok(data) => markdown.push_str(&data),
            Err(error) => eprintln!("Ticks not included in report: {error}"),
        }
    }
    if motion_capture.is_file() {
        match motion::file(&motion_capture, fps) {
            Ok(data) => {
                markdown.push('\n');
                markdown.push_str(&data.markdown);
            }
            Err(error) => {
                eprintln!("Motion not included in report: {error}");
                markdown.push_str("\nMotion capture was invalid; see captured motion.jsonl.\n");
            }
        }
    }
    let output = dir.join("report.md");
    write_new(&output, markdown.as_bytes())?;
    println!("Combined report: {}", output.display());
    Ok(())
}

fn details(metrics: &Metrics, budget: f64) -> String {
    let mut out = String::from("\n## Frame cadence (FPS)\n\n");
    let cadence: Vec<_> = metrics
        .iter()
        .filter(|((_, _, kind), _)| matches!(kind, Kind::Present | Kind::Display))
        .collect();
    if cadence.is_empty() {
        out.push_str("No present/display intervals captured. GPU execution times are not FPS.\n");
    } else {
        out.push_str("Present and displayed cadence are reported separately. Mean FPS is 1000 / mean interval; 1% tail is 1000 / P99 interval.\n\n| Scene | Source | Intervals | Mean FPS | 1% tail FPS | P95 interval ms | Over target interval |\n| --- | --- | ---: | ---: | ---: | ---: | ---: |\n");
        for ((scene, label, kind), series) in cadence {
            let v = &series.samples;
            let slow = v.iter().filter(|value| **value > budget).count();
            let _ = writeln!(
                out,
                "| {} | {} ({kind:?}) | {} | {:.2} | {:.2} | {:.3} | {slow}/{} |",
                clean(scene),
                clean(label),
                v.len(),
                1000. / gpu::mean(v),
                1000. / gpu::percentile(v, 99),
                p95(v),
                v.len()
            );
        }
    }
    out.push_str("\n## Expensive GPU stages\n\n");
    let mut stages: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for ((scene, label, kind), series) in metrics {
        if matches!(kind, Kind::Pass | Kind::StageSummary) {
            let values = &series.samples;
            let aggregate = *kind == Kind::StageSummary;
            let cost = if aggregate {
                median(values)
            } else {
                gpu::mean(values)
            };
            stages
                .entry(scene)
                .or_default()
                .push((label, cost, values, aggregate));
        }
    }
    if stages.is_empty() {
        out.push_str("No stage markers available. Device utilization alone cannot attribute cost to a render pass.\n");
    } else {
        out.push_str("Ranked per scene and sample type. Budget share compares one stage's typical cost with the target frame budget. Stages may overlap or nest; shares do not add up to a frame.\n\n| Scene | Rank | Stage | Data | n | Typical ms | P95 ms | Budget share |\n| --- | ---: | --- | --- | ---: | ---: | ---: | ---: |\n");
        for (scene, rows) in &mut stages {
            rows.sort_by(|a, b| {
                a.3.cmp(&b.3)
                    .then_with(|| b.1.total_cmp(&a.1))
                    .then_with(|| a.0.cmp(b.0))
            });
            let mut ranks = [0, 0];
            for (label, cost, values, aggregate) in rows {
                ranks[*aggregate as usize] += 1;
                let rank = ranks[*aggregate as usize];
                let tail = if *aggregate {
                    "—".into()
                } else {
                    format!("{:.3}", p95(values))
                };
                let source = if *aggregate {
                    "probe summary"
                } else {
                    "sample mean"
                };
                let _ = writeln!(
                    out,
                    "| {} | {rank} | {} | {source} | {} | {cost:.3} | {tail} | {:.1}% |",
                    clean(scene),
                    clean(label),
                    values.len(),
                    100. * (*cost / budget)
                );
            }
        }
    }
    out
}

fn interval(value: Option<&String>) -> Result<std::time::Duration, String> {
    let ms: u64 = value
        .map(String::as_str)
        .unwrap_or("500")
        .parse()
        .map_err(|_| "--interval-ms must be an integer in 200..=10000")?;
    if !(200..=10000).contains(&ms) {
        return Err("--interval-ms must be in 200..=10000".into());
    }
    Ok(std::time::Duration::from_millis(ms))
}

fn sensor_exe(opts: &BTreeMap<String, String>) -> String {
    opts.get("--nvidia-smi")
        .cloned()
        .unwrap_or_else(|| "nvidia-smi".into())
}

fn sample(items: &[String]) -> Result<(), String> {
    let opts = arguments(
        items,
        &["--out", "--seconds", "--interval-ms", "--nvidia-smi"],
    )?;
    let path = Path::new(opts.get("--out").ok_or("sample needs --out FILE")?);
    let secs: u64 = opts
        .get("--seconds")
        .ok_or("sample needs --seconds N")?
        .parse()
        .map_err(|_| "--seconds must be a positive integer")?;
    if !(1..=86400).contains(&secs) {
        return Err("--seconds must be in 1..=86400".into());
    }
    let sampler = telemetry::Sampler::start(
        path.to_path_buf(),
        sensor_exe(&opts),
        interval(opts.get("--interval-ms"))?,
    );
    let count = sampler.finish_after(std::time::Duration::from_secs(secs))?;
    println!("Saved {count} GPU device samples: {}", path.display());
    Ok(())
}

fn telemetry_input(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    telemetry::markdown(&String::from_utf8_lossy(&data))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("report") => report(&args.collect::<Vec<_>>()),
        Some("motion") => motion_report(&args.collect::<Vec<_>>()),
        Some("profile") => profile(&args.collect::<Vec<_>>()),
        Some("low-frames") => low_frames(&args.collect::<Vec<_>>()),
        Some("sample") => sample(&args.collect::<Vec<_>>()),
        #[cfg(windows)]
        Some("stress") => stress::run(&args.collect::<Vec<_>>()),
        #[cfg(not(windows))]
        Some("stress") => Err(
            "stress requires Windows Job Objects; use report to inspect captures on this platform"
                .into(),
        ),
        #[cfg(windows)]
        Some("__stress-target") => {
            stress::gated(|| stress::worker_target(&args.collect::<Vec<_>>()))
        }
        #[cfg(windows)]
        Some("__stress-cpu") => stress::gated(|| {
            stress::worker_cpu(
                args.next()
                    .unwrap_or_default()
                    .parse()
                    .map_err(|_| "invalid CPU worker count")?,
            )
        }),
        #[cfg(windows)]
        Some("__stress-gpu") => stress::gated(|| {
            gpu_pressure::run(
                args.next()
                    .unwrap_or_default()
                    .parse()
                    .map_err(|_| "invalid GPU duty")?,
            )
        }),
        None | Some("-h" | "--help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("--version") => {
            println!("sh-render-profiler {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => Err(format!("unknown command: {other}; use --help")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_frames_passes_summaries_and_comparisons_separately() {
        let (new, _) = gpu::parse(
            "scene,metric,kind,ms\nA,total,frame,18\nA,total,frame,10\nA,p,pass,19\nA,s,summary,22",
        )
        .unwrap();
        let (old, _) = gpu::parse("scene,metric,kind,ms\nA,total,frame,16").unwrap();
        let result = render(&new, Some(&old), None, 60.);
        assert!(result.contains("| A | total | Frame | 2 | 14.000 | 18.000 | 1/2 | -2.000 |"));
        assert!(result.contains("| A | p | Pass | 1 | 19.000 | 19.000 | — | — |"));
        assert!(result.contains("| A | s | Summary | 1 | 22.000 | — | — | — |"));
        assert!(result.contains("1/3 current series matched"));
    }
}
