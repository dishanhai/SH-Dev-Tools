use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
fn run(dir: &std::path::Path, tool: &str, args: Value) -> Vec<Value> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_shdt-game-mcp"))
        .env("SHDT_MCP_DIR", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut i = c.stdin.take().unwrap();
    for m in [
        json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"test","version":"1"},"capabilities":{}}}),
        json!({"method":"notifications/initialized"}),
        json!({"id":2,"method":"tools/list"}),
        json!({"id":3,"method":"tools/call","params":{"name":tool,"arguments":args}}),
    ] {
        let mut m = m;
        m["jsonrpc"] = json!("2.0");
        writeln!(i, "{m}").unwrap();
    }
    drop(i);
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success());
    String::from_utf8(o.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
#[test]
fn round_trip() {
    let dir = std::env::temp_dir().join(format!("shdt-game-mcp-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let call = || {
        let r = run(&dir, "shdt_server_tick_window", json!({}));
        assert_eq!(r.len(), 3);
        assert_eq!(r[0]["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(r[1]["result"]["tools"].as_array().unwrap().len(), 2);
        serde_json::from_str::<Value>(r[2]["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    assert_eq!(call()["status"], "awaiting");
    let p = dir.join("snapshot.json");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut v = json!({"schema":"shdt.game.v1","session_id":"12345678-aaaa-bbbb-cccc-123456789012","seq":1,"sampled_at_ms":now,"state":"running","tick_count":10,"tick_mean_us":135,"tick_max_us":138});
    fs::write(&p, v.to_string()).unwrap();
    assert_eq!(call()["tick_mean_us"], 135);
    v["sampled_at_ms"] = json!(now - 6000);
    fs::write(&p, v.to_string()).unwrap();
    let old = call();
    assert_eq!(old["status"], "stale");
    assert!(old.get("tick_mean_us").is_none());
    v["sampled_at_ms"] = json!(now + 60000);
    fs::write(&p, v.to_string()).unwrap();
    let future = call();
    assert_eq!(future["status"], "invalid");
    assert!(future.get("tick_max_us").is_none());
    v["sampled_at_ms"] = json!(now);
    v["state"] = json!("stopped");
    fs::write(&p, v.to_string()).unwrap();
    assert_eq!(call()["status"], "stopped");
    fs::write(&p, vec![32; 4097]).unwrap();
    assert_eq!(call()["status"], "invalid");
    assert_eq!(
        run(&dir, "shdt_game_status", json!({"path":"anything"}))[2]["error"]["code"],
        -32602
    );
    fs::remove_file(p).unwrap();
    fs::remove_dir(dir).unwrap();
}
