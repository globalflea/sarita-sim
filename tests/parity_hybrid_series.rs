// Copyright (c) 2026 the Sarita project authors

//! The Rust hybrid bridge against `dynamics/tests/fixtures/hybrid_series.json` (family `hybrid_series`,
//! recorded on macOS by the frozen Swift `HybridSimulation`). Each case's
//! model, handlers and run are rebuilt as the exporter builds them and compared with what Swift recorded: every
//! stored time and value bit for bit (names in Swift's order), every boundary (the run's start, then each
//! integrated horizon's end), the dispatched events and state events with their times (and the state events'
//! sources), the summary's counts and the model's final time. `keyframe_continued` is run to the end, scrubbed
//! back to its keyframe at 1.5 s and run to the end again; its series are compared, and must also equal
//! `keyframe_uninterrupted`'s, both Swift's and Rust's.
//!
//! | Cases | Rule | Reason |
//! | :- | :- | :- |
//! | all six | bit-exact; no difference accepted | none arose: bridge, horizon and integrators follow Swift's operation order |
//!
//! Three defects of the Swift dynamics engine do not bite here: no accepted clipped `dp5` step in
//! any case has `t + h != t1` (the condition of two of them; the models' derivatives and outputs do not read the
//! time either), and the hybrid horizon never runs the dense `dp5` loop where the third lives (checked once by
//! instrumenting a scratch copy).

#![cfg(feature = "hybrid")]

mod hybrid_series_support;
mod parity_hybrid;

use hybrid_series_support::read::{Res, cases, field, int, label, same, same_bits};
use hybrid_series_support::replay::{compare, replay};
use serde_json::Value;

#[test]
fn every_swift_recorded_hybrid_run_matches_bit_for_bit() -> Res<()> {
    let cases = cases()?;
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let result = replay(case).and_then(|r| compare(case, &r));
        match result {
            Ok(()) => println!("hybrid_series: {} matches bit for bit", label(i, case)),
            Err(e) => failures.push(format!("{}: {e}", label(i, case))),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// `keyframe_continued` must equal `keyframe_uninterrupted` from the restore on: in Swift's recording, in Rust's
/// replay, and across the two.
#[test]
fn the_scrubbed_and_continued_run_equals_the_uninterrupted_one() -> Res<()> {
    let cases = cases()?;
    let (whole, split) = (&cases[4], &cases[5]);
    let restored = int(field(split, "restored_at_us")?)?;
    same("restored_at_us", &restored, &1_500_000)?;
    // Swift's two recordings: the whole stored history, and the tail of boundaries, events and state events.
    for key in ["time", "variables", "variable_order", "final_time"] {
        same(key, field(split, key)?, field(whole, key)?)?;
    }
    let tail = |case: &Value, key: &str, t: &str| -> Res<Vec<Value>> {
        Ok(field(case, key)?
            .as_array()
            .ok_or(key.to_string())?
            .iter()
            .filter(|v| {
                let at = if t.is_empty() {
                    v.as_i64()
                } else {
                    v.get(t).and_then(Value::as_i64)
                };
                at.is_some_and(|at| at >= restored)
            })
            .cloned()
            .collect())
    };
    same(
        "boundaries",
        &tail(split, "boundaries_us", "")?,
        &tail(whole, "boundaries_us", "")?,
    )?;
    same(
        "events",
        &tail(split, "events", "t_us")?,
        &tail(whole, "events", "t_us")?,
    )?;
    same(
        "state events",
        &tail(split, "state_events", "t_us")?,
        &tail(whole, "state_events", "t_us")?,
    )?;
    // Rust's two replays.
    let (a, b) = (replay(whole)?, replay(split)?);
    same_bits("time", &b.time, &a.time)?;
    same("stored names", &b.variables.len(), &a.variables.len())?;
    for ((name, x), (_, y)) in b.variables.iter().zip(&a.variables) {
        same_bits(name, x, y)?;
    }
    let from = a
        .boundaries
        .iter()
        .position(|&t| t == restored)
        .ok_or("1.5 s is a boundary")?;
    same("boundaries", &b.boundaries, &a.boundaries[from..].to_vec())?;
    let events: Vec<_> = a
        .events
        .iter()
        .filter(|e| e.micros >= restored)
        .cloned()
        .collect();
    same("events", &b.events, &events)
}

/// The comparison is not vacuous: one value changed by one ulp, one boundary moved by 1 µs, one event removed,
/// each in a copy of the fixture in memory, is detected.
#[test]
fn a_tampered_fixture_is_detected() -> Res<()> {
    let cases = cases()?;
    let mut checked = 0;
    for (i, case) in cases.iter().enumerate() {
        let rust = replay(case)?;
        compare(case, &rust)?;
        let first_var = field(case, "variable_order")?[0]
            .as_str()
            .ok_or("name")?
            .to_string();
        let last_var = field(case, "variable_order")?
            .as_array()
            .and_then(|a| a.last())
            .and_then(Value::as_str)
            .ok_or("name")?
            .to_string();
        let mut tamperings: Vec<(String, Value)> = Vec::new();
        for path in [
            format!("/variables/{first_var}/137"),
            format!("/variables/{last_var}/{}", rust.time.len() - 1),
            "/time/42".to_string(),
            "/final_time".to_string(),
        ] {
            let mut t = case.clone();
            let v = t.pointer_mut(&path).ok_or(path.clone())?;
            let bits =
                u64::from_str_radix(v.as_str().ok_or("hex")?, 16).map_err(|e| e.to_string())?;
            *v = Value::String(format!("{:016x}", bits ^ 1));
            tamperings.push((format!("{path} by one ulp"), t));
        }
        let mut t = case.clone();
        let b = t.pointer_mut("/boundaries_us/1").ok_or("boundary")?;
        *b = Value::from(int(b)? + 1);
        tamperings.push(("/boundaries_us/1 by 1 µs".to_string(), t));
        let mut t = case.clone();
        let events = t
            .get_mut("events")
            .and_then(Value::as_array_mut)
            .ok_or("events")?;
        events.remove(events.len() / 2);
        tamperings.push(("one event removed".to_string(), t));
        if !field(case, "state_events")?
            .as_array()
            .ok_or("state_events")?
            .is_empty()
        {
            let mut t = case.clone();
            let s = t.pointer_mut("/state_events/0/t_us").ok_or("state event")?;
            *s = Value::from(int(s)? - 1);
            tamperings.push(("/state_events/0/t_us by 1 µs".to_string(), t));
        }
        let mut t = case.clone();
        let k = t
            .pointer_mut("/summary/dispatched_events")
            .ok_or("summary")?;
        *k = Value::from(int(k)? + 1);
        tamperings.push(("summary.dispatched_events + 1".to_string(), t));
        for (what, tampered) in tamperings {
            match compare(&tampered, &rust) {
                Err(e) => {
                    println!("{} tampered ({what}): detected: {e}", label(i, case));
                    checked += 1;
                }
                Ok(()) => return Err(format!("{}: {what} was not detected", label(i, case))),
            }
        }
    }
    println!("hybrid_series: {checked} tamperings detected");
    Ok(())
}
