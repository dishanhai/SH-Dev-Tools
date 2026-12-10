use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const STATUS: &str = "shdt_game_status";
const TICKS: &str = "shdt_server_tick_window";
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn state(s: &str) -> Value {
    json!({"status":s})
}

fn read_snapshot(dir: &Path, ticks: bool) -> Value {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(dir.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return state("invalid");
        }
    }
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return state("invalid");
    }
    for ancestor in dir.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(m) if !linked(&m) && m.is_dir() => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            _ => return state("invalid"),
        }
    }
    let path = dir.join("snapshot.json");
    match fs::symlink_metadata(&path) {
        Ok(m) if !linked(&m) && m.is_file() && m.len() <= 4096 => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return state("awaiting"),
        _ => return state("invalid"),
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); /* FILE_FLAG_OPEN_REPARSE_POINT */
    }
    let Ok(file) = opts.open(path) else {
        return state("unavailable");
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && !linked(&m) && m.len() <= 4096)
    {
        return state("invalid");
    }
    let mut bytes = Vec::new();
    if file.take(4097).read_to_end(&mut bytes).is_err() || bytes.len() > 4096 {
        return state("invalid");
    }
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return state("invalid");
    };
    let Some(t) = v["sampled_at_ms"].as_u64() else {
        return state("invalid");
    };
    let Some(seq) = v["seq"].as_u64().filter(|n| *n > 0) else {
        return state("invalid");
    };
    let Some(id) = v["session_id"].as_str().filter(|s| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, c)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    c == 45
                } else {
                    c.is_ascii_hexdigit()
                }
            })
    }) else {
        return state("invalid");
    };
    let Some(count) = v["tick_count"].as_u64() else {
        return state("invalid");
    };
    let now = now_ms();
    if v["schema"] != "shdt.game.v1"
        || t > now
        || !matches!(v["state"].as_str(), Some("stopped" | "running"))
    {
        return state("invalid");
    }
    let mean = v.get("tick_mean_us");
    let max = v.get("tick_max_us");
    if !(if count == 0 {
        mean == Some(&Value::Null) && max == Some(&Value::Null)
    } else {
        matches!((mean.and_then(Value::as_u64),max.and_then(Value::as_u64)),(Some(a),Some(b)) if a<=b)
    }) {
        return state("invalid");
    }
    let s = if v["state"] == "stopped" {
        "stopped"
    } else if now - t > 5000 {
        "stale"
    } else {
        "sampled"
    };
    let mut out = json!({"status":s,"sampled_at_ms":t,"age_ms":now-t,"session_id":id,"seq":seq});
    if ticks && s == "sampled" {
        out["tick_count"] = json!(count);
        out["tick_mean_us"] = v["tick_mean_us"].clone();
        out["tick_max_us"] = v["tick_max_us"].clone();
    }
    out
}
fn err(id: &Value, code: i32, msg: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}})
}
fn dispatch(v: Value, stage: &mut u8) -> Option<Value> {
    let id = &v["id"];
    if v["jsonrpc"] != "2.0"
        || !v["method"].is_string()
        || (v.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64()))
    {
        return Some(err(&Value::Null, -32600, "Invalid Request"));
    }
    let method = v["method"].as_str()?;
    if v.get("id").is_none() {
        if method == "notifications/initialized" && *stage == 1 {
            *stage = 2
        };
        return None;
    }
    let p = &v["params"];
    let result = match method {
        "initialize" if *stage == 0 => {
            let Some(requested) = p["protocolVersion"].as_str() else {
                return Some(err(id, -32602, "Missing protocolVersion"));
            };
            if !p["capabilities"].is_object()
                || !p["clientInfo"]["name"].is_string()
                || !p["clientInfo"]["version"].is_string()
            {
                return Some(err(id, -32602, "Invalid client metadata"));
            }
            *stage = 1;
            json!({"protocolVersion":if VERSIONS.contains(&requested){requested}else{VERSIONS[0]},"capabilities":{"tools":{}},"serverInfo":{"name":"shdt-game-mcp","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if *stage != 2 => return Some(err(id, -32600, "Session not initialized")),
        "tools/list" => {
            json!({"tools":([(STATUS,"Read Forge server tick recorder heartbeat and freshness."),(TICKS,"Read the latest measured completed server tick window in microseconds, not TPS.")].map(|(name,desc)|json!({"name":name,"description":desc,"inputSchema":{"type":"object","properties":{},"additionalProperties":false},"annotations":{"readOnlyHint":true,"openWorldHint":false}})))})
        }
        "tools/call" => {
            if p.get("arguments")
                .is_some_and(|a| !a.as_object().is_some_and(|m| m.is_empty()))
            {
                return Some(err(id, -32602, "This tool takes no arguments"));
            }
            let ticks = match p["name"].as_str() {
                Some(STATUS) => false,
                Some(TICKS) => true,
                _ => return Some(err(id, -32602, "Unknown tool")),
            };
            let s = env::var_os("SHDT_MCP_DIR").map_or_else(
                || state("not_configured"),
                |dir| read_snapshot(Path::new(&dir), ticks),
            );
            json!({"content":[{"type":"text","text":s.to_string()}]})
        }
        _ => return Some(err(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut stage = 0;
    loop {
        let mut line = Vec::new();
        let n = (&mut input).take(65537).read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n > 65536 {
            out.write_all(
                err(&Value::Null, -32600, "Frame too large")
                    .to_string()
                    .as_bytes(),
            )?;
            out.write_all(b"\n")?;
            out.flush()?;
            return Ok(());
        }
        let response = match serde_json::from_slice(&line) {
            Ok(v) => dispatch(v, &mut stage),
            Err(_) => Some(err(&Value::Null, -32700, "Parse error")),
        };
        if let Some(r) = response {
            writeln!(out, "{r}")?;
            out.flush()?
        }
    }
}
