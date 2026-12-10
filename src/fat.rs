use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Stdio},
};

pub struct Hotspot {
    pub id: String,
    pub share: f64,
    pub note: String,
}

pub fn parse(bytes: &[u8]) -> Result<Vec<Hotspot>, String> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let root: Value =
        serde_json::from_slice(bytes).map_err(|err| format!("invalid FAT JSON: {err}"))?;
    let rows = root["hotspots"]
        .as_array()
        .ok_or("missing FAT hotspots array")?;
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row["id"].as_str().ok_or("missing FAT hotspot id")?;
        let share = row["share"]
            .as_f64()
            .filter(|v| *v >= 0.0 && v.is_finite())
            .ok_or("invalid FAT hotspot share")?;
        let note = row["why_not"]
            .as_str()
            .or_else(|| row["blockers"].as_array()?.first()?.as_str())
            .unwrap_or("");
        result.push(Hotspot {
            id: id.into(),
            share,
            note: note.into(),
        });
    }
    result.sort_by(|a, b| b.share.total_cmp(&a.share));
    Ok(result)
}

pub fn capture(
    exe: &str,
    dir: &str,
    duration: Option<&str>,
    command: &[String],
    output: &Path,
    [gpu_csv, tick_capture, motion_capture]: [&Path; 3],
) -> Result<Vec<Hotspot>, String> {
    let mut child = Command::new(exe);
    child
        .env("SH_RENDER_GPU_CSV", gpu_csv)
        .env("SH_TICK_JSONL", tick_capture)
        .env("SH_MOTION_JSONL", motion_capture)
        .args(["scan", "--json", "--dir", dir]);
    if let Some(duration) = duration {
        let seconds: u64 = duration
            .parse()
            .map_err(|_| "--duration must be a positive integer")?;
        if seconds == 0 {
            return Err("--duration must be a positive integer".into());
        }
        child.args(["--duration", duration]);
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .map_err(|e| format!("{}: {e}", output.display()))?;
    let result = child
        .arg("--")
        .args(command)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {exe}: {e}"))?;
    use std::io::Write;
    file.write_all(&result.stdout)
        .map_err(|e| format!("{}: {e}", output.display()))?;
    if !result.status.success() {
        return Err(format!(
            "FAT exited with {}; output retained at {}",
            result.status,
            output.display()
        ));
    }
    parse(&result.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fat_089_json() {
        let rows = parse(br#"{"hotspots":[{"id":"world.tick","share":0.112,"blockers":[]},{"id":"frame.readImage","share":0.39,"why_not":"returns BufferedImage"}]}"#).unwrap();
        assert_eq!(rows[0].id, "frame.readImage");
        assert_eq!(rows[0].share, 0.39);
        assert_eq!(rows[0].note, "returns BufferedImage");
    }

    #[test]
    fn distinguishes_empty_from_invalid() {
        assert!(parse(br#"{"hotspots":[]}"#).unwrap().is_empty());
        assert!(parse(br#"{"error":"failed"}"#).is_err());
    }
}
