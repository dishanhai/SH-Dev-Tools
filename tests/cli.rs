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
