use serde_json::Value;
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

#[derive(Default)]
struct Tick {
    wall_ms: u64,
    duration: Option<u64>,
    samples: u64,
    sample_age: u64,
    state: String,
    stack: Vec<String>,
}

fn number(value: &Value, field: &str) -> Result<u64, String> {
    value[field]
        .as_u64()
        .ok_or_else(|| format!("invalid {field}"))
}

fn markdown(reader: impl BufRead) -> Result<String, String> {
    let mut ticks = BTreeMap::<u64, Tick>::new();
    let mut config = None;
    let mut footer = None;
    let mut truncated = false;

    for (index, line) in reader.lines().enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let entry: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(e) if e.is_eof() && config.is_some() && footer.is_none() => {
                truncated = true;
                continue;
            }
            Err(e) => return Err(format!("tick capture line {}: {e}", index + 1)),
        };
        if truncated || footer.is_some() {
            return Err(format!("unexpected record at line {}", index + 1));
        }
        match entry["kind"].as_str() {
            Some("header") if config.is_none() && number(&entry, "version")? == 1 => {
                let threshold = number(&entry, "threshold_us")?;
                let budget = number(&entry, "budget_us")?;
                if threshold == 0 || budget == 0 {
                    return Err("tick threshold and budget must be positive".into());
                }
                config = Some((threshold, budget));
            }
            Some("tick" | "stack") if config.is_some() => {
                let seq = number(&entry, "seq")?;
                if seq == 0 {
                    return Err("tick sequence cannot be zero".into());
                }
                let tick = ticks.entry(seq).or_default();
                let wall = number(&entry, "wall_ms")?;
                if tick.wall_ms != 0 && tick.wall_ms != wall {
                    return Err(format!("mismatched wall clock for tick {seq}"));
                }
                tick.wall_ms = wall;
                let elapsed = number(&entry, "elapsed_us")?;
                if entry["kind"] == "tick" {
                    if tick.duration.replace(elapsed).is_some() {
                        return Err(format!("duplicate timing for tick {seq}"));
                    }
                } else {
                    let state = entry["state"].as_str().ok_or("invalid thread state")?;
                    let stack = entry["stack"].as_array().ok_or("missing stack array")?;
                    if !stack.iter().all(Value::is_string) {
                        return Err("invalid stack frame".into());
                    }
                    tick.samples += 1;
                    if tick.samples == 1 || elapsed > tick.sample_age {
                        tick.sample_age = elapsed;
                        tick.state = state.to_owned();
                        tick.stack = stack
                            .iter()
                            .filter_map(Value::as_str)
                            .take(12)
                            .map(str::to_owned)
                            .collect();
                    }
                }
            }
            Some("end") if config.is_some() => {
                footer = Some((
                    entry["reason"]
                        .as_str()
                        .ok_or("invalid stop reason")?
                        .to_owned(),
                    number(&entry, "dropped")?,
                ));
            }
            _ => {
                return Err(format!(
                    "unexpected or unsupported tick record at line {}",
                    index + 1
                ));
            }
        }
    }
    let (threshold, budget) = config.ok_or("missing tick capture v1 header")?;
    let mut times: Vec<_> = ticks.values().filter_map(|tick| tick.duration).collect();
    times.sort_unstable();
    let mut out = String::from("\n## Minecraft server ticks\n\n");
    if let Some((reason, dropped)) = footer {
        writeln!(
            out,
            "Capture ended: {}. Dropped timing records: {dropped}.",
            plain(&reason)
        )
        .unwrap();
    } else {
        out.push_str("No clean end marker; capture may be ongoing, interrupted or incomplete.\n");
    }
    if truncated {
        out.push_str("An incomplete final record was skipped.\n");
    }
    writeln!(
        out,
        "Tick budget: {:.2} ms. Stack trigger: {:.2} ms.",
        ms(budget),
        ms(threshold)
    )
    .unwrap();
    if let Some(&max) = times.last() {
        let p = |n: usize| times[(times.len() * n).div_ceil(100) - 1];
        let over = times.iter().filter(|&&time| time > budget).count();
        writeln!(out, "\n**{} completed ticks** · P50 {:.2} ms · P95 {:.2} ms · P99 {:.2} ms · max {:.2} ms · over budget {over}/{}",
            times.len(), ms(p(50)), ms(p(95)), ms(p(99)), ms(max), times.len()).unwrap();
    } else {
        out.push_str("\nNo completed tick timings.\n");
    }
    let mut slow: Vec<_> = ticks
        .iter()
        .filter(|(_, tick)| {
            tick.duration
                .is_some_and(|time| time > budget || time >= threshold)
                || tick.samples > 0
        })
        .collect();
    slow.sort_by_key(|(seq, tick)| {
        (
            std::cmp::Reverse(tick.duration.unwrap_or(tick.sample_age)),
            **seq,
        )
    });
    if !slow.is_empty() {
        writeln!(
            out,
            "\n### Longest captured ticks ({})\n",
            slow.len().min(12)
        )
        .unwrap();
    }
    for (seq, tick) in slow.into_iter().take(12) {
        let duration = tick.duration.map_or_else(
            || format!("≥{:.2} ms (no completion recorded)", ms(tick.sample_age)),
            |d| format!("{:.2} ms", ms(d)),
        );
        writeln!(
            out,
            "- **Tick {seq}**: {duration}; start {} Unix ms; {} stack sample(s).",
            tick.wall_ms, tick.samples
        )
        .unwrap();
        if tick.samples > 0 {
            writeln!(
                out,
                "  - Latest sampled stack at {:.2} ms: {}",
                ms(tick.sample_age),
                plain(&tick.state)
            )
            .unwrap();
            for frame in &tick.stack {
                writeln!(out, "    - {}", plain(frame)).unwrap();
            }
        }
    }
    out.push_str("\nTick duration measures the Forge server tick event window; it is not TPS. Stacks are observations, not proof of the cause.\n");
    Ok(out)
}

fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_control() {
            out.push(' ');
            continue;
        }
        if "\\`*_{}[]<>#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn ms(us: u64) -> f64 {
    us as f64 / 1000.
}

pub fn file(path: &Path) -> Result<String, String> {
    let reader = File::open(path)
        .map(BufReader::new)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    markdown(reader)
}

#[cfg(test)]
mod tests {
    use super::markdown;

    #[test]
    fn reports_ticks_and_in_flight_stalls_without_inventing_completion() {
        let jsonl = concat!(
            "{\"kind\":\"header\",\"version\":1,\"threshold_us\":50000,\"budget_us\":50000}\n",
            "{\"kind\":\"tick\",\"seq\":1,\"wall_ms\":100,\"elapsed_us\":10000}\n",
            "{\"kind\":\"stack\",\"seq\":2,\"wall_ms\":150,\"elapsed_us\":58000,\"state\":\"RUNNABLE\",\"stack\":[\"Server.tick\"]}\n",
            "{\"kind\":\"tick\",\"seq\":2,\"wall_ms\":150,\"elapsed_us\":75000}\n",
            "{\"kind\":\"stack\",\"seq\":3,\"wall_ms\":250,\"elapsed_us\":300000,\"state\":\"BLOCKED\",\"stack\":[\"Level.tick\"]}\n",
            "{\"kind\":\"tick\",",
        );
        let out = markdown(jsonl.as_bytes()).unwrap();
        for expected in [
            "over budget 1/2",
            "P99 75.00",
            "≥300.00 ms",
            "Server.tick",
            "1 stack sample(s)",
            "incomplete final record",
            "No clean end marker",
        ] {
            assert!(out.contains(expected), "{out}");
        }
    }

    #[test]
    fn rejects_unsupported_schema() {
        assert!(markdown(b"{\"kind\":\"header\",\"version\":2}\n".as_slice()).is_err());
    }
}
