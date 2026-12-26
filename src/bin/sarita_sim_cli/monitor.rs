// Copyright (c) 2026 the Sarita project authors

//! `bench-monitor`: `response(trigger, response, within 5 s)`
//! over synthetic traces, one sample per ms, each sample a trigger with probability `p`, answered after 0 to 6 s:
//! sparse (`p = 2·10⁻⁵`) and dense (`p = 0.1`), evaluated by the three-valued `TraceEvaluator`. Swift also times
//! its pre-B2 recursive engine (`LegacyLTLReference`); in Rust that engine is test-only (`tests/legacy_ltl/`), so
//! it is not in the binary.

use crate::CliError;
use crate::args::Args;
use crate::output::{Report, say, time};
use sarita_sim::verification::{
    SimProperty, TemporalFormula, TraceEvaluator, TraceSample, Verdict,
};
use sarita_sim::{VirtualTime, Xoshiro256StarStar};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const OPTIONS: &[&str] = &["samples", "densities", "seed"];

/// One sample of the synthetic trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    trigger: bool,
    response: bool,
}

/// Swift's `trace(count:triggerProbability:seed:)`: sample `i` at `i` ms; a trigger draws its response's offset
/// `⌊u·6000⌋` samples ahead (0 is the trigger's own sample).
fn trace(count: u64, p: f64, seed: u64) -> Result<Vec<TraceSample<Sample>>, CliError> {
    let mut rng = Xoshiro256StarStar::new(seed);
    let mut response_at = BTreeSet::new();
    let mut samples = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    for i in 0..count {
        let trigger = rng.next_f64() < p;
        if trigger {
            response_at.insert(i + (rng.next_f64() * 6_000.0) as u64);
        }
        let state = Sample {
            trigger,
            response: response_at.remove(&i),
        };
        let time = VirtualTime::from_millis(i).map_err(CliError::failed)?;
        samples.push(TraceSample::new(time, state));
    }
    Ok(samples)
}

fn formula() -> Result<TemporalFormula<Sample>, CliError> {
    let trigger = SimProperty::boolean("trigger", |s: &Sample| s.trigger);
    let response = SimProperty::boolean("response", |s: &Sample| s.response);
    let deadline = VirtualTime::from_secs(5).map_err(CliError::failed)?;
    Ok(TemporalFormula::response(
        TemporalFormula::atom(trigger),
        TemporalFormula::atom(response),
        Some(deadline),
    ))
}

/// Swift's `describe(_:)`.
fn describe(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Satisfied { margin, scope } => format!("satisfied ({scope:?}, margin {margin})"),
        Verdict::Violated(w) => format!("violated at sample {} (t={})", w.index, w.time),
        Verdict::Inconclusive { pending, .. } => format!("inconclusive: {pending}"),
    }
}

/// The deterministic part of a verdict, as JSON.
fn verdict_json(verdict: &Verdict) -> Value {
    match verdict {
        Verdict::Satisfied { scope, .. } => {
            json!({ "verdict": "satisfied", "scope": format!("{scope:?}") })
        }
        Verdict::Violated(w) => {
            json!({ "verdict": "violated", "index": w.index, "time_ns": w.time.ticks() })
        }
        Verdict::Inconclusive { .. } => json!({ "verdict": "inconclusive" }),
    }
}

pub fn run(args: &Args) -> Result<(), CliError> {
    let counts = args.list("samples", &[10_000_u64, 1_000_000])?;
    let densities = args.list("densities", &["sparse".to_owned(), "dense".to_owned()])?;
    let seed = args.get("seed", 42_u64)?;
    let json = args.json;
    let densities = densities
        .into_iter()
        .map(|label| match label.as_str() {
            "sparse" => Ok((label, 2e-5)),
            "dense" => Ok((label, 0.1)),
            other => Err(CliError::Usage(format!("unknown density '{other}'"))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let formula = formula()?;
    let mut report = Report::default();
    report.workload("samples", counts.clone());
    let labels: Vec<&str> = densities.iter().map(|(label, _)| label.as_str()).collect();
    report.workload("densities", labels);
    report.workload("seed", seed);
    report.workload("deadline_s", 5);
    say(
        json,
        "Monitor benchmark: response(trigger, r, within: 5 s), one sample per ms",
    );
    for (label, p) in &densities {
        let p = *p;
        report.workload(&format!("p_{label}"), p);
        for &count in &counts {
            let samples = trace(count, p, seed)?;
            let triggers = samples.iter().filter(|s| s.state.trigger).count();
            let (verdict, elapsed) =
                time(|| TraceEvaluator::default().evaluate(&formula, &samples));
            let verdict = verdict.map_err(CliError::failed)?;
            say(
                json,
                format!(
                    "  {label} TraceEvaluator, {count} samples: {elapsed:?}  → {}",
                    describe(&verdict)
                ),
            );
            let key = format!("{label}_{count}");
            let mut entry = verdict_json(&verdict);
            if let Some(object) = entry.as_object_mut() {
                object.insert("triggers".to_owned(), Value::from(triggers));
            }
            report.count(&key, entry);
            report.wall(&key, elapsed);
        }
        say(
            json,
            format!(
                "  {label} pre-B2 recursive engine: not in the Rust binary (test-only reference)"
            ),
        );
    }
    if json {
        report.print_json("bench-monitor");
    }
    Ok(())
}
