use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::Write as _,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const QUERY: &str = "--query-gpu=uuid,name,utilization.gpu,memory.used,memory.total";
const HEADER: &str = "unix_ms,gpu_uuid,gpu_name,gpu_busy_pct,vram_used_mib,vram_total_mib";

#[derive(Default)]
struct Gpu {
    busy: Vec<f64>,
    memory: Vec<(f64, f64)>,
    samples: usize,
    first: u64,
    last: u64,
}

fn optional(text: &str) -> Result<Option<f64>, String> {
    if matches!(text, "" | "N/A" | "[N/A]" | "[Not Supported]") {
        return Ok(None);
    }
    let n: f64 = text
        .parse()
        .map_err(|_| format!("invalid sensor value: {text}"))?;
    if !n.is_finite() || n < 0. {
        return Err(format!("invalid sensor value: {text}"));
    }
    Ok(Some(n))
}

pub fn markdown(source: &str) -> Result<String, String> {
    let mut lines = source.trim_start_matches('\u{feff}').lines();
    if lines.next() != Some(HEADER) {
        return Err("invalid GPU telemetry header".into());
    }
    let mut gpus = BTreeMap::<(&str, &str), Gpu>::new();
    for line in lines.filter(|line| !line.trim().is_empty()) {
        let values: Vec<_> = line.split(',').map(str::trim).collect();
        let [time, id, name, busy, used, total] = values.as_slice() else {
            return Err("invalid GPU telemetry row".into());
        };
        let time: u64 = time
            .parse()
            .map_err(|_| "invalid GPU telemetry timestamp")?;
        if id.is_empty() || name.is_empty() {
            return Err("missing GPU identity".into());
        }
        let g = gpus.entry((id, name)).or_default();
        g.first = if g.samples == 0 {
            time
        } else {
            g.first.min(time)
        };
        g.last = g.last.max(time);
        g.samples += 1;
        if let Some(n) = optional(busy)? {
            if n > 100. {
                return Err("GPU busy percentage exceeds 100".into());
            }
            g.busy.push(n);
        }
        if let (Some(u), Some(t)) = (optional(used)?, optional(total)?) {
            if t == 0. || u > t {
                return Err("invalid VRAM used/total pair".into());
            }
            g.memory.push((u, t));
        }
    }
    if gpus.is_empty() {
        return Err("no GPU telemetry samples".into());
    }
    let mut result = String::from(
        "\n## GPU utilization and VRAM\n\nDevice-wide NVIDIA readings; other processes are included. VRAM occupancy is used/total allocated capacity, not memory bandwidth or per-process allocation.\n\n| GPU | Samples | Span s | Busy mean / P95 / peak | VRAM mean / peak | Peak VRAM MiB used / total |\n| --- | ---: | ---: | --- | --- | --- |\n",
    );
    for ((id, name), g) in gpus {
        let busy = if g.busy.is_empty() {
            "—".into()
        } else {
            format!(
                "{:.1}% / {:.1}% / {:.1}% (n={})",
                crate::gpu::mean(&g.busy),
                crate::gpu::p95(&g.busy),
                g.busy.iter().copied().fold(0., f64::max),
                g.busy.len()
            )
        };
        let ratios: Vec<_> = g.memory.iter().map(|(u, t)| 100. * (u / t)).collect();
        let (vram, mib) = if let Some((u, t)) = g
            .memory
            .iter()
            .max_by(|(a, b), (c, d)| (a / b).total_cmp(&(c / d)))
        {
            (
                format!(
                    "{:.1}% / {:.1}% (n={})",
                    crate::gpu::mean(&ratios),
                    100. * (u / t),
                    ratios.len()
                ),
                format!("{u:.0} / {t:.0}"),
            )
        } else {
            ("—".into(), "—".into())
        };
        let _ = writeln!(
            result,
            "| {} ({}) | {} | {:.2} | {busy} | {vram} | {mib} |",
            crate::clean(name),
            crate::clean(id),
            g.samples,
            (g.last - g.first) as f64 / 1000.
        );
    }
    Ok(result)
}

pub struct Sampler {
    stop: Sender<()>,
    thread: JoinHandle<Result<usize, String>>,
}

impl Sampler {
    pub fn start(path: PathBuf, exe: String, interval: Duration) -> Self {
        let (stop, recv) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            writeln!(file, "{HEADER}").map_err(|e| e.to_string())?;
            let mut count = 0;
            loop {
                let output = Command::new(&exe)
                    .args([QUERY, "--format=csv,noheader,nounits"])
                    .output()
                    .map_err(|e| format!("cannot run {exe}: {e}"))?;
                if !output.status.success() {
                    return Err(format!(
                        "{exe}: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
                let timestamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_millis();
                for line in String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                {
                    // Name is the only free-form field; it may contain a comma on some devices.
                    let (uuid, rest) = line.split_once(',').ok_or("malformed nvidia-smi output")?;
                    let mut fields = rest.rsplitn(4, ',');
                    let (Some(total), Some(used), Some(busy), Some(name)) =
                        (fields.next(), fields.next(), fields.next(), fields.next())
                    else {
                        return Err("malformed nvidia-smi output".into());
                    };
                    writeln!(
                        file,
                        "{timestamp},{},{},{},{},{}",
                        uuid.trim(),
                        name.trim().replace(',', " "),
                        busy.trim(),
                        used.trim(),
                        total.trim()
                    )
                    .map_err(|e| e.to_string())?;
                    count += 1;
                }
                match recv.recv_timeout(interval) {
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    _ => break,
                }
            }
            if count == 0 {
                Err("no GPU telemetry samples".into())
            } else {
                Ok(count)
            }
        });
        Self { stop, thread }
    }

    pub fn finish_after(self, duration: Duration) -> Result<usize, String> {
        let start = std::time::Instant::now();
        while !self.thread.is_finished() && start.elapsed() < duration {
            thread::sleep(
                duration
                    .saturating_sub(start.elapsed())
                    .min(Duration::from_millis(100)),
            );
        }
        self.finish()
    }

    pub fn finish(self) -> Result<usize, String> {
        let _ = self.stop.send(());
        self.thread
            .join()
            .map_err(|_| "GPU sampler thread failed")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_devices_and_missing_values_separate() {
        let md = markdown(&format!(
            "{HEADER}\n0,A,GPU A,50,4096,8192\n1000,A,GPU A,100,6144,8192\n0,B,GPU B,N/A,N/A,N/A"
        ))
        .unwrap();
        assert!(md.contains("75.0% / 100.0% / 100.0% (n=2)"));
        assert!(md.contains("62.5% / 75.0% (n=2) | 6144 / 8192"));
        assert!(md.contains("GPU B (B) | 1 | 0.00 | — | — | —"));
        assert!(markdown(&format!("{HEADER}\n1,A,GPU,101,9000,8192")).is_err());
    }
}
