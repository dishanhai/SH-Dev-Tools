#![cfg(windows)]

use std::{
    alloc::{Layout, alloc, dealloc},
    fs,
    process::{Command, exit},
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn memory_fixture() {
    if std::env::var_os("SHDT_TEST_ALLOC").is_none() {
        return;
    }
    let layout = Layout::from_size_align(384 * 1024 * 1024, 4096).unwrap();
    // This integration fixture is itself inside a job capped at 96 MiB.
    let p = unsafe { alloc(layout) };
    if p.is_null() {
        eprintln!("out of memory: stress fixture allocation was denied");
        exit(17);
    }
    unsafe { dealloc(p, layout) };
}

fn capture_dir(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "shdt-stress-test-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn job_denies_over_budget_allocation_and_writes_a_report() {
    let path = capture_dir("memory");
    let run = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .args(["stress", "--capture-dir"])
        .arg(&path)
        .args([
            "--memory-mib",
            "96",
            "--seconds",
            "8",
            "--nvidia-smi",
            "shdt-test-no-sensor.exe",
            "--",
        ])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "memory_fixture", "--nocapture"])
        .env("SHDT_TEST_ALLOC", "1")
        .output()
        .unwrap();
    assert!(
        !run.status.success(),
        "expected the workload to fail at its OS limit"
    );
    let report = fs::read_to_string(path.join("report.md")).unwrap_or_else(|e| {
        panic!(
            "{e}; runner stderr: {}",
            String::from_utf8_lossy(&run.stderr)
        )
    });
    assert!(
        report.contains("96 MiB") && report.contains("workload failed"),
        "{report}"
    );
    assert!(
        report.contains("allocation failure text in workload.log"),
        "{report}"
    );
    assert!(
        fs::read_to_string(path.join("workload.log"))
            .unwrap()
            .contains("allocation was denied")
    );
}

#[test]
fn rejects_out_of_range_limits_without_launching_workload() {
    let path = capture_dir("invalid");
    let run = Command::new(env!("CARGO_BIN_EXE_sh-render-profiler"))
        .args(["stress", "--capture-dir"])
        .arg(&path)
        .args(["--gpu-duty", "0", "--", "not-an-executable"])
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("--gpu-duty must be in 1..=100"));
    assert!(!path.exists());
}
