mod fat;
mod gpu;

use gpu::{Kind, Metrics, median, p95};
use std::{collections::BTreeMap, env, fmt::Write, fs, path::Path, process::ExitCode};

const HELP: &str = "sh-render-profiler
  report --gpu FILE [--baseline FILE] [--fat-report JSON] [--fps N] [--out FILE]
  profile --capture-dir NEW_DIR [--fat EXE] [--project DIR] [--duration SECS] -- COMMAND [ARGS...]

GPU input: scene,metric,kind,ms CSV, or a supported GTSH probe log.
profile launches FAT once and preserves its JSON. Set the workload to write GPU CSV to
the SH_RENDER_GPU_CSV environment variable path for a combined report.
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
        "# Render performance\n\nTarget: {fps} FPS ({budget:.3} ms/frame). Budget is evaluated only on raw full-frame samples.\n"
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
    out.push_str("\n## GPU timings\n\nRaw rows show sample median/p95. Probe summaries may already be averages or medians; their p95 is not inferred. Pass times may overlap and are not added.\n\n");
    out.push_str("| Scene | Metric | Kind | n | Median ms | P95 ms | Over budget | Baseline Δ ms |\n| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |\n");
    for ((scene, metric, kind), series) in metrics {
        let samples = &series.samples;
        let mid = median(samples);
        let tail = if *kind == Kind::Summary {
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
        &["--gpu", "--baseline", "--fat-report", "--fps", "--out"],
    )?;
    let (metrics, skipped) = gpu_input(opts.get("--gpu").ok_or("report requires --gpu")?)?;
    let previous = opts
        .get("--baseline")
        .map(|p| gpu_input(p).map(|r| r.0))
        .transpose()?;
    let cpu = opts
        .get("--fat-report")
        .map(|p| read(p).and_then(|b| fat::parse(&b)))
        .transpose()?;
    let fps: f64 = opts
        .get("--fps")
        .map(String::as_str)
        .unwrap_or("60")
        .parse()
        .map_err(|_| "--fps must be a positive number")?;
    if !fps.is_finite() || fps <= 0. || !(1000. / fps).is_finite() {
        return Err("--fps must be a positive finite number".into());
    }
    if skipped > 0 {
        eprintln!("Skipped {skipped} non-timing log lines.");
    }
    let markdown = render(&metrics, previous.as_ref(), cpu.as_deref(), fps);
    if let Some(out) = opts.get("--out") {
        write_new(Path::new(out), markdown.as_bytes())?;
    } else {
        print!("{markdown}");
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

fn profile(items: &[String]) -> Result<(), String> {
    let pos = items
        .iter()
        .position(|s| s == "--")
        .ok_or("profile needs -- COMMAND")?;
    let (opts, command) = (&items[..pos], &items[pos + 1..]);
    if command.is_empty() {
        return Err("profile needs -- COMMAND".into());
    }
    let opts = arguments(opts, &["--capture-dir", "--fat", "--project", "--duration"])?;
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
    let exe = opts
        .get("--fat")
        .map(String::as_str)
        .unwrap_or("fast-anything");
    let duration = opts.get("--duration").map(String::as_str);
    let cpu = fat::capture(exe, project, duration, command, &report_path, &csv)?;
    println!(
        "FAT capture: {} ({} hotspots)",
        report_path.display(),
        cpu.len()
    );
    if csv.is_file() {
        let (metrics, _) = gpu_input(csv.to_str().ok_or("GPU CSV path is not UTF-8")?)?;
        let markdown = render(&metrics, None, Some(&cpu), 60.);
        let output = dir.join("report.md");
        write_new(&output, markdown.as_bytes())?;
        println!("Combined report: {}", output.display());
    } else {
        println!(
            "No GPU CSV emitted. Run report --gpu FILE --fat-report JSON to combine a separate capture."
        );
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("report") => report(&args.collect::<Vec<_>>()),
        Some("profile") => profile(&args.collect::<Vec<_>>()),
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
