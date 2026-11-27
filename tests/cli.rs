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
