use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Frame,
    Present,
    Display,
    Pass,
    Summary,
    StageSummary,
}

#[derive(Debug)]
pub struct Series {
    pub samples: Vec<f64>,
}

pub type Metrics = BTreeMap<(String, String, Kind), Series>;

pub fn add(out: &mut Metrics, scene: &str, metric: &str, kind: Kind, value: f64) {
    out.entry((scene.into(), metric.into(), kind))
        .or_insert_with(|| Series { samples: vec![] })
        .samples
        .push(value);
}

pub fn ms(text: &str) -> Option<f64> {
    let value: f64 = text.trim().parse().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn field(line: &str, key: &str) -> Option<f64> {
    ms(line.split_once(key)?.1.split_whitespace().next()?)
}

fn import_probe(out: &mut Metrics, line: &str) -> bool {
    if let Some((distance, _)) = line
        .strip_prefix("z=")
        .and_then(|s| s.split_once(" M, trace "))
        && let Some(frame) = field(line, ": trace + composite ")
    {
        let scene = format!("Kerr {distance} M");
        // Preserve the trace plan in the key: different grid sizes are not repeat trials.
        let plan = line
            .split_once(" M, ")
            .unwrap()
            .1
            .split_once(": ")
            .unwrap()
            .0;
        for (metric, value) in [
            ("trace + composite", Some(frame)),
            ("pilot", field(line, ", pilot ")),
            ("base", field(line, ", base ")),
        ] {
            if let Some(value) = value {
                add(
                    out,
                    &scene,
                    &format!("{metric} ({plan})"),
                    if metric == "trace + composite" {
                        Kind::Summary
                    } else {
                        Kind::StageSummary
                    },
                    value,
                );
            }
        }
        return true;
    }
    if let Some((scene, values)) = line.split_once(" host GPU full ")
        && let (Some(full), Some(reused)) = (
            ms(values.split_whitespace().next().unwrap_or("")),
            field(values, "one rebake and three reused frames "),
        )
    {
        add(out, scene, "white full", Kind::Summary, full);
        add(
            out,
            scene,
            "white one rebake + three reuse",
            Kind::Summary,
            reused,
        );
        return true;
    }
    if let Some(rest) = line.strip_prefix("Host moving GPU ")
        && let Some((pair, _)) = rest.rsplit_once(" ms")
    {
        let parts: Vec<&str> = pair.split_whitespace().collect();
        let n = parts.len();
        if n >= 4
            && let (Some(full), Some(layered)) = (ms(parts[n - 3]), ms(parts[n - 1]))
        {
            let scene = format!("White moving: {}", parts[..n - 3].join(" "));
            add(out, &scene, "full", Kind::Summary, full);
            add(out, &scene, "layered", Kind::Summary, layered);
            return true;
        }
    }
    if let Some(rest) = line.strip_prefix("Legacy ")
        && let Some(value) = field(rest, " GPU ")
    {
        add(
            out,
            &format!("Legacy {}", rest.split_whitespace().next().unwrap_or("?")),
            "single pass",
            Kind::Summary,
            value,
        );
        return true;
    }
    false
}

pub fn parse(source: &str) -> Result<(Metrics, usize), String> {
    let mut out = Metrics::new();
    let mut skipped = 0;
    let rows = source
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let mut csv = false;
    for (index, line) in rows.enumerate() {
        if index == 0 && line == "scene,metric,kind,ms" {
            csv = true;
            continue;
        }
        if csv {
            let columns: Vec<_> = line.split(',').map(str::trim).collect();
            if columns.len() != 4 || columns[0].is_empty() || columns[1].is_empty() {
                return Err(format!("data row {}: expected scene,metric,kind,ms", index));
            }
            let kind = match columns[2] {
                "frame" => Kind::Frame,
                "present" => Kind::Present,
                "display" => Kind::Display,
                "pass" => Kind::Pass,
                "summary" => Kind::Summary,
                _ => {
                    return Err(format!(
                        "data row {}: kind must be frame, pass, present, display or summary",
                        index
                    ));
                }
            };
            let value = ms(columns[3])
                .ok_or_else(|| format!("data row {}: invalid milliseconds", index))?;
            if matches!(kind, Kind::Present | Kind::Display) && value <= 0. {
                return Err(format!(
                    "data row {index}: cadence intervals must be positive"
                ));
            }
            add(&mut out, columns[0], columns[1], kind, value);
        } else if !import_probe(&mut out, line) {
            skipped += 1;
        }
    }
    if out.is_empty() {
        return Err("no recognized GPU timings; expected CSV or a GTSH probe log".into());
    }
    Ok((out, skipped))
}

pub fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[mid - 1], sorted[mid])
    } else {
        sorted[mid]
    }
}

pub fn mean(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    values.iter().map(|v| v / n).sum()
}

pub fn p95(values: &[f64]) -> f64 {
    percentile(values, 95)
}

pub fn percentile(values: &[f64], percent: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() - 1 - sorted.len() * (100 - percent) / 100]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_statistics() {
        let samples: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        assert_eq!(median(&samples), 10.5);
        assert_eq!(p95(&samples), 19.);
    }

    #[test]
    fn rejects_bad_capture() {
        for value in ["NaN", "-1", "inf", ""] {
            assert!(parse(&format!("scene,metric,kind,ms\nA,B,frame,{value}")).is_err());
        }
        assert!(parse("no GPU metrics found").is_err());
    }

    #[test]
    fn keeps_kerr_plans_separate() {
        let (got, skipped) = parse("head\nz=4.7 M, trace 310x194, transfer 439x274 × 2: trace + composite 13.047 ms/frame, pilot 1.271 ms, base 6.659 ms\nz=4.7 M, trace 160x112, transfer 0x0 × 2: trace + composite 10 ms/frame, pilot 1 ms, base 2 ms").unwrap();
        assert_eq!(got.len(), 6);
        assert_eq!(skipped, 1);
        assert_eq!(got.keys().filter(|k| k.2 == Kind::StageSummary).count(), 4);
    }

    #[test]
    fn imports_white_and_legacy() {
        let (got, _) = parse("2560x1600 host GPU full 19.28 ms, one rebake and three reused frames 6.80 ms/frame, RGB cache/depth error 0.0036 / 0.0015\nHost moving GPU with stars, particles and sloped terrain 24.48 → 9.02 ms\nLegacy z26.0-i89-x0.00 center=000000 warm=692 animated=918199 GPU 1.710 ms").unwrap();
        assert_eq!(got.len(), 5);
        assert_eq!(
            got[&(
                "White moving: with stars, particles and sloped terrain".into(),
                "layered".into(),
                Kind::Summary
            )]
                .samples,
            vec![9.02]
        );
    }
}
