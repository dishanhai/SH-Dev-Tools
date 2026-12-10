use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write,
    fs,
    path::Path,
};

const SCHEMA: &str = "shdt.motion.v1";
const CLOCK: &str = "capture-relative-monotonic";
const EPSILON: f64 = 0.001;

#[derive(Clone, Copy)]
struct Sample {
    time: f64,
    progress: Option<f64>,
}

struct Case {
    name: String,
    expected_motion: bool,
    begin: f64,
    end: Option<f64>,
    samples: Vec<Sample>,
    gaps: Vec<f64>,
    checks: BTreeMap<String, String>,
}

struct Capture {
    source: String,
    mode: String,
    sample_kind: String,
    plan: BTreeMap<String, BTreeSet<String>>,
    cases: BTreeMap<String, Case>,
}

fn label(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|v| !v.trim().is_empty() && v.len() <= 160 && !v.chars().any(char::is_control))
}

fn parse(input: &str) -> Result<Capture, String> {
    let mut lines = input
        .trim_start_matches('\u{feff}')
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty());
    let row = |i: usize, line: &str| -> Result<Value, String> {
        serde_json::from_str(line).map_err(|e| format!("motion line {}: {e}", i + 1))
    };
    let (i, first) = lines.next().ok_or("empty motion capture")?;
    let header = row(i, first)?;
    if header["schema"] != SCHEMA || header["clock"] != CLOCK {
        return Err(format!(
            "expected {SCHEMA} with {CLOCK} clock; no cross-clock alignment is inferred"
        ));
    }
    let mut capture = Capture {
        source: label(&header["source"])
            .ok_or("missing capture source")?
            .into(),
        mode: header["mode"]
            .as_str()
            .filter(|v| matches!(*v, "runtime" | "fixture"))
            .ok_or("capture mode must be runtime or fixture")?
            .into(),
        sample_kind: match header.get("sample_kind") {
            None => "callback",
            Some(v) => v
                .as_str()
                .filter(|v| matches!(*v, "callback" | "app-frame-start" | "display"))
                .ok_or("sample_kind must be callback, app-frame-start or display")?,
        }
        .into(),
        plan: BTreeMap::new(),
        cases: BTreeMap::new(),
    };
    let mut previous = 0.;
    for (i, line) in lines {
        let row = row(i, line)?;
        let bad = |why: &str| format!("motion line {}: {why}", i + 1);
        if row.get("clock").is_some_and(|clock| clock != CLOCK) {
            return Err(bad(
                "mixed clocks; per-event clock differs from the capture clock",
            ));
        }
        let time = row["t_ms"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= previous)
            .ok_or_else(|| {
                bad("t_ms must be finite, nonnegative and nondecreasing in capture order")
            })?;
        previous = time;
        let event = label(&row["event"]).ok_or_else(|| bad("missing event"))?;
        if event == "plan" {
            let name = label(&row["case"]).ok_or_else(|| bad("missing plan case"))?;
            let mut checks = BTreeSet::new();
            for value in row["checks"]
                .as_array()
                .ok_or_else(|| bad("missing plan checks array"))?
            {
                let check = label(value).ok_or_else(|| bad("invalid planned check"))?;
                if !checks.insert(check.to_owned()) {
                    return Err(bad("duplicate planned check"));
                }
            }
            if capture.plan.insert(name.into(), checks).is_some() {
                return Err(bad("duplicate planned case"));
            }
            continue;
        }
        let id = label(&row["id"]).ok_or_else(|| bad("missing id"))?;
        if event == "begin" {
            let name = label(&row["case"]).ok_or_else(|| bad("missing case"))?;
            let expected_motion = match row["expected"].as_str() {
                Some("motion") => true,
                Some("static") => false,
                _ => return Err(bad("expected must be motion or static")),
            };
            if capture
                .cases
                .insert(
                    id.into(),
                    Case {
                        name: name.into(),
                        expected_motion,
                        begin: time,
                        end: None,
                        samples: Vec::new(),
                        gaps: Vec::new(),
                        checks: BTreeMap::new(),
                    },
                )
                .is_some()
            {
                return Err(bad("duplicate case execution id"));
            }
            continue;
        }
        let case = capture
            .cases
            .get_mut(id)
            .ok_or_else(|| bad("unknown execution id"))?;
        // Terminal UI checks can be made after animation measurement ends.
        if case.end.is_some() && event != "check" {
            return Err(bad("event after end"));
        }
        match event {
            "sample" => {
                let progress = if row["progress"].is_null() {
                    None
                } else {
                    Some(
                        row["progress"]
                            .as_f64()
                            .filter(|v| (0. ..=1.).contains(v))
                            .ok_or_else(|| bad("progress must be an observed value from 0 to 1"))?,
                    )
                };
                case.samples.push(Sample { time, progress });
            }
            "gap" => case.gaps.push(time),
            "check" => {
                let check = label(&row["check"]).ok_or_else(|| bad("missing check name"))?;
                let state = row["status"]
                    .as_str()
                    .filter(|v| matches!(*v, "pass" | "fail" | "skip"))
                    .ok_or_else(|| bad("check status must be pass, fail or skip"))?;
                if case.checks.insert(check.into(), state.into()).is_some() {
                    return Err(bad("duplicate check in one execution"));
                }
            }
            "end" => case.end = Some(time),
            _ => return Err(bad("unknown motion event")),
        }
    }
    Ok(capture)
}

fn positive_intervals(case: &Case) -> impl Iterator<Item = (Sample, Sample, f64)> + '_ {
    let mut gaps = case.gaps.iter().copied().peekable();
    case.samples.windows(2).filter_map(move |p| {
        let mut interrupted = false;
        while gaps.peek().is_some_and(|t| *t <= p[1].time) {
            // Equality is ambiguous at capture timestamp precision; exclude the boundary.
            interrupted |= gaps.next().unwrap() >= p[0].time;
        }
        let dt = p[1].time - p[0].time;
        (!interrupted && dt > 0.).then_some((p[0], p[1], dt))
    })
}

fn case_report(id: &str, case: &Case, budget: f64) -> Value {
    let freeze_min = (budget * 4.).max(80.);
    let mut intervals = Vec::new();
    let mut spikes = Vec::new();
    let mut freezes = Vec::new();
    let mut prior = VecDeque::with_capacity(31);
    let mut anchor: Option<Sample> = None;
    let mut last_end = None;
    let mut over = 0;
    let mut run = 0;
    let mut longest_run = 0;
    let mut measured_pairs = 0;
    let flush_freeze = |anchor: Option<Sample>, last: Option<f64>, freezes: &mut Vec<Value>| {
        if let Some((a, t)) = anchor.zip(last).filter(|(a, t)| *t - a.time >= freeze_min) {
            freezes.push(json!({"start_ms":a.time, "end_ms":t}));
        }
    };
    for (start, end, dt) in positive_intervals(case) {
        if last_end != Some(start.time) {
            prior.clear();
            run = 0;
            flush_freeze(anchor.take(), last_end, &mut freezes);
        }
        last_end = Some(end.time);
        intervals.push(dt);
        let values = start.progress.zip(end.progress);
        measured_pairs += usize::from(values.is_some());
        if !case.expected_motion {
            continue;
        }
        if dt > budget {
            over += 1;
            run += 1;
            longest_run = longest_run.max(run);
        } else {
            run = 0;
        }
        let local = (prior.len() >= 8).then(|| crate::median(prior.make_contiguous()));
        let spike = dt >= budget * 2. || local.is_some_and(|m| dt >= (m * 2.).max(m + 4.));
        if spike {
            spikes.push(
                json!({"start_ms":start.time, "end_ms":end.time, "interval_ms":dt,
                "prior_median_ms":local}),
            );
        }
        if prior.len() == 31 {
            prior.pop_front();
        }
        prior.push_back(dt);

        if dt > budget * 1.5 || values.is_none() {
            flush_freeze(anchor.take(), Some(start.time), &mut freezes);
            continue;
        }
        let a = anchor.get_or_insert(start);
        if a.progress
            .zip(end.progress)
            .is_none_or(|(x, y)| (x - y).abs() > EPSILON)
        {
            flush_freeze(Some(*a), Some(start.time), &mut freezes);
            *a = end;
        }
    }
    flush_freeze(anchor, last_end, &mut freezes);

    let mut min_progress = 1.0_f64;
    let mut max_progress = 0.0_f64;
    let mut measured = 0;
    for progress in case.samples.iter().filter_map(|s| s.progress) {
        measured += 1;
        min_progress = min_progress.min(progress);
        max_progress = max_progress.max(progress);
    }
    let changed = max_progress - min_progress > EPSILON;
    let completed = case.end.is_some() && case.gaps.is_empty();
    let observation = if !completed || measured_pairs == 0 {
        "indeterminate"
    } else if case.expected_motion {
        if changed {
            "motion-observed"
        } else {
            "no-motion-observed"
        }
    } else if changed {
        "unexpected-motion"
    } else if measured_pairs == intervals.len() {
        "expected-stillness"
    } else {
        "indeterminate"
    };
    let cadence = if intervals.is_empty() {
        Value::Null
    } else {
        json!({
            "intervals":intervals.len(),
            "over_budget":case.expected_motion.then_some(over),
            "longest_over_budget_run":case.expected_motion.then_some(longest_run),
            "median_ms":crate::median(&intervals), "p95_ms":crate::p95(&intervals),
            "p99_ms":crate::gpu::percentile(&intervals, 99),
            "max_ms":intervals.iter().copied().reduce(f64::max).unwrap()
        })
    };
    let cadence_complete = completed && !intervals.is_empty();
    let progress_complete = cadence_complete && measured_pairs == intervals.len();
    let sample_head_ms = case.samples.first().map(|sample| sample.time - case.begin);
    let sample_tail_ms = case
        .end
        .zip(case.samples.last())
        .map(|(end, sample)| end - sample.time);
    json!({"id":id, "case":case.name, "expected":if case.expected_motion {"motion"} else {"static"},
        "begin_ms":case.begin, "end_ms":case.end, "samples":case.samples.len(),
        "progress_samples":measured, "gaps_ms":case.gaps, "observation":observation,
        "checks":case.checks, "sample_cadence":cadence, "diagnostics_complete":cadence_complete,
        "progress_complete":progress_complete, "sample_head_ms":sample_head_ms, "sample_tail_ms":sample_tail_ms,
        "sample_stalls":spikes, "local_freeze_candidates":freezes})
}

pub struct Report {
    pub markdown: String,
    pub data: Value,
    pub failures: usize,
    pub incomplete: usize,
}

pub fn file(path: &Path, fps: f64) -> Result<Report, String> {
    let read = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    analyze(&read, fps).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn analyze(input: &str, fps: f64) -> Result<Report, String> {
    let capture = parse(input)?;
    let ceiling = 1000. / fps;
    let mut out = format!(
        "# Motion and UI quality\n\nSource: {} · {} · sampling: {} · {CLOCK}. Target: {fps} FPS ({ceiling:.3} ms).\n\nCallback and application frame-start cadence are not displayed FPS. No cross-clock correlation is performed. Stalls and local freezes are diagnostic candidates, not automatically CI failures. Visual judgment still requires human review.\n",
        crate::clean(&capture.source),
        capture.mode,
        capture.sample_kind
    );
    let mut failures = 0;
    let mut check_counts = [0; 3];
    let mut incomplete = if capture.plan.is_empty() { 1 } else { 0 };
    let cases: Vec<_> = capture
        .cases
        .iter()
        .map(|(id, case)| case_report(id, case, ceiling))
        .collect();
    let mut coverage = Vec::new();
    let mut covered = 0;
    for (name, checks) in &capture.plan {
        let matching: Vec<_> = capture
            .cases
            .values()
            .filter(|case| &case.name == name)
            .collect();
        let missing: Vec<_> = checks
            .iter()
            .filter(|c| {
                !matching.is_empty()
                    && matching.iter().any(|run| {
                        !matches!(
                            run.checks.get(*c).map(String::as_str),
                            Some("pass" | "fail")
                        )
                    })
            })
            .collect();
        covered += usize::from(!matching.is_empty());
        incomplete += usize::from(matching.is_empty() || !missing.is_empty());
        coverage.push(
            json!({"case":name,"attempts":matching.len(),"planned_checks":checks,
            "missing_or_skipped":missing}),
        );
    }
    let _ = writeln!(
        out,
        "\n## Coverage\n\nPlanned cases executed: {covered}/{}. No full-project coverage is inferred.",
        capture.plan.len()
    );
    for row in &coverage {
        let _ = writeln!(
            out,
            "- {}: {} executions; required checks not verified in every execution: {}",
            crate::clean(row["case"].as_str().unwrap()),
            row["attempts"],
            row["missing_or_skipped"]
        );
    }
    out.push_str("\n## Executions\n");
    for case in &cases {
        let observation = case["observation"].as_str().unwrap();
        let checks = case["checks"].as_object().unwrap();
        for status in checks.values() {
            let index = match status.as_str() {
                Some("pass") => 0,
                Some("fail") => 1,
                _ => 2,
            };
            check_counts[index] += 1;
        }
        failures += usize::from(observation == "unexpected-motion");
        incomplete += usize::from(
            case["progress_complete"] != true
                || matches!(observation, "indeterminate" | "no-motion-observed"),
        );
        let _ = writeln!(
            out,
            "\n### {} ({})\n\nObservation: **{observation}** · {} samples · {} explicit gaps.",
            crate::clean(case["case"].as_str().unwrap()),
            crate::clean(case["id"].as_str().unwrap()),
            case["samples"],
            case["gaps_ms"].as_array().unwrap().len()
        );
        if case["end_ms"].is_null() {
            out.push_str("Missing end marker; outcome unknown.\n");
        }
        if case["progress_complete"] != true {
            out.push_str("Incomplete property sampling; cannot certify full transition.\n");
        }
        for (field, description) in [
            ("sample_head_ms", "before the first sample"),
            ("sample_tail_ms", "after the last sample"),
        ] {
            if let Some(ms) = case[field].as_f64().filter(|ms| *ms >= ceiling * 2.) {
                let _ = writeln!(
                    out,
                    "{ms:.3} ms {description}; this part of the window was not observed."
                );
            }
        }
        if !case["sample_cadence"].is_null() {
            let t = &case["sample_cadence"];
            let _ = writeln!(
                out,
                "Sample intervals: {}, P95 {:.3} ms, P99 {:.3} ms, max {:.3} ms{}.",
                t["intervals"],
                t["p95_ms"].as_f64().unwrap(),
                t["p99_ms"].as_f64().unwrap(),
                t["max_ms"].as_f64().unwrap(),
                if case["diagnostics_complete"] == true {
                    ""
                } else {
                    " (partial capture)"
                }
            );
        }
        for (field, label) in [
            ("sample_stalls", "Sample stall candidate"),
            ("local_freeze_candidates", "Local freeze candidate"),
        ] {
            let values = case[field].as_array().unwrap();
            let _ = writeln!(out, "{label}s: {}.", values.len());
            for v in values.iter().take(20) {
                let _ = writeln!(
                    out,
                    "- {:.3}–{:.3} ms on capture clock",
                    v["start_ms"].as_f64().unwrap(),
                    v["end_ms"].as_f64().unwrap()
                );
            }
        }
        for (check, state) in checks {
            let _ = writeln!(
                out,
                "- {}: {}",
                crate::clean(check),
                state.as_str().unwrap()
            );
        }
    }
    let [passed_checks, failed_checks, skipped_checks] = check_counts;
    failures += failed_checks;
    let _ = writeln!(
        out,
        "\nQuality checks: {passed_checks} passed, {failed_checks} failed, {skipped_checks} skipped."
    );
    let _ = writeln!(
        out,
        "\nChecks failed or unexpected static motion: {failures}. Coverage or observation gaps: {incomplete}."
    );
    Ok(Report {
        markdown: out,
        failures,
        incomplete,
        data: json!({
            "schema":"shdt.motion.report.v1", "clock":CLOCK, "source":capture.source,
            "mode":capture.mode, "sample_kind":capture.sample_kind, "fps_target":fps, "planned":capture.plan.len(), "covered":covered,
            "coverage":coverage, "executions":cases, "failures":failures, "incomplete":incomplete,
            "checks":{"passed":passed_checks,"failed":failed_checks,"skipped":skipped_checks},
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_stalls_from_expected_stillness() {
        let report = analyze(include_str!("../examples/motion.jsonl"), 60.).unwrap();
        assert_eq!(report.failures, 0);
        assert_eq!(report.incomplete, 0);
        assert_eq!(report.data["covered"], 2);
        let executions = report.data["executions"].as_array().unwrap();
        let reduced = &executions[0];
        assert_eq!(reduced["observation"], "expected-stillness");
        assert_eq!(reduced["sample_cadence"]["max_ms"], 64.);
        assert_eq!(reduced["sample_cadence"]["over_budget"], Value::Null);
        assert!(reduced["sample_stalls"].as_array().unwrap().is_empty());
        let motion = &executions[1];
        assert_eq!(motion["observation"], "motion-observed");
        assert_eq!(motion["sample_stalls"][0]["start_ms"], 32.);
        assert_eq!(motion["sample_stalls"][0]["interval_ms"], 50.);
    }

    #[test]
    fn local_freeze_means_observed_property_stops_while_callbacks_continue() {
        let mut input = format!(
            "{{\"schema\":\"{SCHEMA}\",\"clock\":\"{CLOCK}\",\"source\":\"fixture\",\"mode\":\"fixture\"}}\n"
        );
        input.push_str("{\"t_ms\":0,\"event\":\"begin\",\"id\":\"a\",\"case\":\"layout\",\"expected\":\"motion\"}\n");
        for n in 0..9 {
            let p = match n {
                0 => 0.,
                8 => 0.9,
                _ => 0.5,
            };
            writeln!(
                input,
                "{{\"t_ms\":{},\"event\":\"sample\",\"id\":\"a\",\"progress\":{p}}}",
                n * 16
            )
            .unwrap();
        }
        input.push_str("{\"t_ms\":128,\"event\":\"end\",\"id\":\"a\"}\n");
        let report = analyze(&input, 60.).unwrap();
        let execution = &report.data["executions"][0];
        assert_eq!(
            execution["local_freeze_candidates"],
            json!([{"start_ms":16.,"end_ms":112.}])
        );
        assert!(execution["sample_stalls"].as_array().unwrap().is_empty());
    }

    #[test]
    fn never_interprets_a_known_lost_sample_as_a_stall() {
        let fixture = include_str!("../examples/motion.jsonl");
        let with_gap = fixture.replace(
            "{\"t_ms\":82,\"event\":\"sample\"",
            "{\"t_ms\":70,\"event\":\"gap\",\"id\":\"toggle-1\"}\n{\"t_ms\":82,\"event\":\"sample\"",
        );
        let result = analyze(&with_gap, 60.).unwrap();
        let execution = &result.data["executions"][1];
        assert_eq!(execution["observation"], "indeterminate");
        assert_eq!(execution["diagnostics_complete"], false);
        assert_eq!(execution["sample_cadence"]["max_ms"], 16.);
        assert!(execution["sample_stalls"].as_array().unwrap().is_empty());
        assert_eq!(result.incomplete, 1);
    }

    #[test]
    fn keeps_unplanned_missing_skipped_and_failed_checks_distinct() {
        let fixture = include_str!("../examples/motion.jsonl");
        let with_changes = fixture
            .replace(
                "\"focus.restore\",\"primary.clickable\"",
                "\"focus.restore\",\"primary.clickable\",\"contrast.minimum\"",
            )
            .replace(
                "\"focus.restore\",\"status\":\"pass\"",
                "\"focus.restore\",\"status\":\"fail\"",
            )
            .replace(
                "\"primary.clickable\",\"status\":\"pass\"",
                "\"primary.clickable\",\"status\":\"skip\"",
            );
        let report = analyze(&with_changes, 60.).unwrap();
        assert_eq!(report.data["covered"], 2);
        assert_eq!(report.failures, 1);
        assert_eq!(report.incomplete, 2);
        assert_eq!(
            report.data["coverage"][1]["missing_or_skipped"],
            json!(["contrast.minimum", "primary.clickable"])
        );
    }

    #[test]
    fn refuses_mixed_or_reordered_clocks() {
        let fixture = include_str!("../examples/motion.jsonl");
        let bad_clock = fixture.replace(CLOCK, "wall-clock");
        assert!(
            analyze(&bad_clock, 60.)
                .err()
                .unwrap()
                .contains("no cross-clock")
        );
        let mixed_clock = fixture.replace("\"t_ms\":82,", "\"t_ms\":82,\"clock\":\"different\",");
        assert!(
            analyze(&mixed_clock, 60.)
                .err()
                .unwrap()
                .contains("mixed clocks")
        );
        let out_of_order = fixture.replace("\"t_ms\":82", "\"t_ms\":20");
        assert!(
            analyze(&out_of_order, 60.)
                .err()
                .unwrap()
                .contains("nondecreasing")
        );
    }

    #[test]
    fn missing_or_single_observation_is_not_completed_in_any_mode() {
        let fixture = include_str!("../examples/motion.jsonl");
        let missing = fixture.replace(
            "\"t_ms\":16,\"event\":\"sample\",\"id\":\"toggle-1\",\"progress\":0.2",
            "\"t_ms\":16,\"event\":\"sample\",\"id\":\"toggle-1\"",
        );
        let missing = missing
            .replace(",\"progress\":0.4", "")
            .replace(",\"progress\":0.7", "")
            .replace(
                "\"t_ms\":98,\"event\":\"sample\",\"id\":\"toggle-1\",\"progress\":1",
                "\"t_ms\":98,\"event\":\"sample\",\"id\":\"toggle-1\"",
            );
        let report = analyze(&missing, 60.).unwrap();
        assert_eq!(report.data["executions"][1]["observation"], "indeterminate");
        assert_eq!(
            report.data["executions"][1]["sample_stalls"][0]["interval_ms"],
            50.
        );
        assert_eq!(report.incomplete, 1);
    }
}
