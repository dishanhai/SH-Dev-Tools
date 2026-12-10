use std::process::Command;

#[test]
fn produces_combined_report_from_examples() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "report",
            "--gpu",
            "examples/gpu.csv",
            "--fat-report",
            "examples/fat.json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("demo.Renderer.render"));
    assert!(report.contains("18.400 | 2/3"));
}

#[test]
fn rejects_missing_flag_value() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .args(["report", "--gpu", "--fps"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("missing value for --gpu"));
}

#[test]
fn reports_fps_gpu_telemetry_and_ranked_passes() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "report",
            "--gpu",
            "examples/detailed-gpu.csv",
            "--telemetry",
            "examples/telemetry.csv",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("Game swap (Present) | 2 | 50.00 | 41.67"));
    assert!(report.contains("| 1 | Kerr trace | sample mean | 2 | 6.700 | 7.100"));
    assert!(report.contains("| 2 | Composite | sample mean"));
    assert!(report.contains("77.5% / 90.0% / 90.0% (n=2)"));
    assert!(report.contains("62.5% / 75.0% (n=2) | 6144 / 8192"));
}

#[test]
fn reports_tick_only_capture() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["report", "--ticks", "examples/ticks.jsonl"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8(out.stdout).unwrap();
    for expected in [
        "3 completed ticks",
        "P99 76.80 ms",
        "over budget 1/3",
        "example.ChunkWork.flush",
    ] {
        assert!(report.contains(expected), "{report}");
    }
}

#[test]
fn reports_momentary_low_frames_from_raw_capture() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "low-frames",
            "--frames",
            "examples/frames.csv",
            "--context",
            "2",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("Frame 10: 15.000 ms (local spike"));
    assert!(report.contains("Refraction 12.000 ms"));
}

#[test]
fn motion_cli_emits_reports_and_supports_deterministic_gates() {
    let cli = env!("CARGO_BIN_EXE_sh-render-profiler");
    let out = Command::new(cli)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "motion",
            "--events",
            "examples/motion.jsonl",
            "--fps",
            "120",
            "--gate",
            "complete",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("Target: 120 FPS (8.333 ms)"));
    assert!(report.contains("Planned cases executed: 2/2."));
    assert!(report.contains("expected-stillness"));
    assert!(report.contains("32.000–82.000"));
    assert!(report.contains("fixture"));
}

#[test]
fn profile_rejects_invalid_fps_before_starting_capture() {
    let out = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .args(["profile", "--fps", "NaN", "--", "do-not-launch"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--fps must be a positive finite number")
    );
}

#[test]
fn motion_cli_keeps_failed_gate_evidence_and_combines_report() {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };
    let cli = env!("CARGO_BIN_EXE_sh-render-profiler");
    let dir = std::env::temp_dir().join(format!(
        "shdt-motion-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let fixture = include_str!("../examples/motion.jsonl");
    let partial = fixture
        .lines()
        .filter(|line| !line.contains("reduced-1"))
        .filter(|line| !line.contains("\"case\":\"inspector.reduced-motion\""))
        .map(|line| {
            line.replace(",\"progress\":0.7", "")
                .replace(
                    "\"t_ms\":99,\"event\":\"end\"",
                    "\"t_ms\":180,\"event\":\"end\"",
                )
                .replace("\"t_ms\":100", "\"t_ms\":181")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dir.join("capture.jsonl"), partial).unwrap();
    let output = Command::new(cli)
        .current_dir(&dir)
        .args([
            "motion",
            "--events",
            "capture.jsonl",
            "--json-out",
            "report.json",
            "--out",
            "report.md",
            "--gate",
            "complete",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("motion gate complete: 0 failures"));
    let evidence: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("report.json")).unwrap()).unwrap();
    let motion = &evidence["executions"][0];
    assert_eq!(motion["observation"], "motion-observed");
    assert_eq!(motion["progress_complete"], false);
    assert_eq!(motion["sample_tail_ms"], 82.);
    let report = fs::read_to_string(dir.join("report.md")).unwrap();
    assert!(
        report
            .contains("82.000 ms after the last sample; this part of the window was not observed.")
    );
    let out = Command::new(cli)
        .current_dir(&dir)
        .args(["report", "--motion-events", "capture.jsonl"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("# Motion and UI quality"));
    fs::remove_file(dir.join("capture.jsonl")).unwrap();
    fs::remove_file(dir.join("report.json")).unwrap();
    fs::remove_file(dir.join("report.md")).unwrap();
    fs::remove_dir(dir).unwrap();
}
