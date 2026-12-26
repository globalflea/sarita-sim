// Copyright (c) 2026 the Sarita project authors

//! Monitors as data on a scenario run: violation status, stop on violation and resume, rewinding with a scrub,
//! a monitor attached late, and the observation log.

#![cfg(feature = "scenario")]

mod scenario_support;

use sarita_sim::VirtualTime;
use sarita_sim::scenario::{MonitorDocument, ObservedPoint, RunOutcome, ScenarioRun};
use scenario_support::{ball_scenario, run_to_end, var};
use serde_json::{Value, json};

fn monitor(stop: bool, limit: f64) -> Value {
    json!({ "schema": 1, "name": "bounce", "signals": [{ "name": "h", "value": var("ball", "height") }],
            "invariants": [{ "kind": "at_least", "name": "h ≥ limit", "value": { "signal": "h" }, "limit": limit }],
            "formulas": [{ "name": "rises", "formula": { "op": "eventually_within", "d_us": 500000,
                "f": { "op": "atom", "atom": { "kind": "within", "name": "up", "value": { "signal": "h" },
                                               "lower": 0.2, "upper": 2.0 } } } }],
            "stop_on_violation": stop })
}

fn run_with(monitors: Vec<Value>) -> ScenarioRun {
    let run =
        json!({ "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000 });
    let mut doc = ball_scenario(run, false);
    doc["monitors"] = Value::Array(monitors);
    ScenarioRun::from_json(&doc.to_string()).expect("scenario")
}

fn status(run: &ScenarioRun) -> Value {
    serde_json::to_value(run.monitor_status().expect("status")).expect("json")
}

#[test]
fn a_violated_invariant_is_reported_with_its_first_violation() {
    let mut run = run_with(vec![monitor(false, 0.05)]);
    assert_eq!(run_to_end(&mut run, Some(100)), RunOutcome::Finished);
    let s = status(&run);
    let m = &s["monitors"][0];
    assert_eq!(m["name"], "bounce");
    assert_eq!(m["first_violation"]["name"], "h ≥ limit");
    let t = m["first_violation"]["time_ns"].as_u64().expect("time");
    assert!(
        t > 400_000_000 && t < 500_000_000,
        "first bounce at ≈0.45 s: {t}"
    );
    assert_eq!(m["verdicts"][0]["verdict"], "violated");
    assert_eq!(m["verdicts"].as_array().map(Vec::len), Some(2));
    assert!(m["observations"].as_u64().expect("count") > 300);
    assert_eq!(s["schema"], 1);
}

#[test]
fn stop_on_violation_stops_the_run_and_step_resumes_it() {
    let mut run = run_with(vec![monitor(true, 0.05)]);
    assert_eq!(run_to_end(&mut run, None), RunOutcome::StoppedByMonitor);
    let at = run.time();
    assert!(at < run.until());
    assert_eq!(run.summary().status.as_deref(), Some("stopped_by_monitor"));
    // Each property stops the run at its first violation only: at most twice more, then the run reaches its end.
    let mut stops = 1;
    while run_to_end(&mut run, Some(1000)) == RunOutcome::StoppedByMonitor {
        stops += 1;
        assert!(stops <= 2, "one stop per property");
    }
    assert_eq!(stops, 2, "the invariant, then the formula");
    assert_eq!(run.time(), run.until());
    assert_eq!(
        run.step(None).expect("step"),
        RunOutcome::Finished,
        "a finished run stays finished"
    );
}

#[test]
fn a_scrub_rewinds_the_monitor_to_the_uninterrupted_status() {
    let mut whole = run_with(vec![monitor(false, 0.05)]);
    run_to_end(&mut whole, Some(64));
    let mut scrubbed = run_with(vec![monitor(false, 0.05)]);
    run_to_end(&mut scrubbed, None);
    let target = VirtualTime::from_millis(1000).expect("1 s");
    while scrubbed.scrub(target, Some(10)).expect("scrub") == RunOutcome::Suspended {}
    assert_eq!(scrubbed.time(), target);
    assert_eq!(run_to_end(&mut scrubbed, Some(64)), RunOutcome::Finished);
    assert_eq!(status(&scrubbed), status(&whole));
    assert_eq!(
        scrubbed.series("ball", "y").expect("y"),
        whole.series("ball", "y").expect("y")
    );
}

#[test]
fn a_monitor_attached_late_restarts_at_the_keyframe_a_scrub_restores() {
    let mut run = run_with(vec![]);
    run_to_end(&mut run, None);
    let doc = MonitorDocument::from_json(&monitor(false, 0.05).to_string()).expect("monitor");
    assert_eq!(run.add_monitor(doc).expect("add"), 0);
    let keyframes = run.keyframe_times();
    assert_eq!(keyframes.len(), 7, "0, 0.5, …, 3 s");
    let target = keyframes[3];
    run.drain_observations();
    while run.scrub(target, None).expect("scrub") == RunOutcome::Suspended {}
    run_to_end(&mut run, None);
    let s = status(&run);
    let m = &s["monitors"][0];
    // It saw exactly what the run observed from the restored keyframe on.
    let seen = run.drain_observations().observations;
    assert_eq!(m["observations"].as_u64(), Some(seen.len() as u64));
    assert!(seen.iter().all(|o| o.time_ns >= target.ticks()) && seen.len() > 151);
    assert!(m["first_violation"]["time_ns"].as_u64().expect("violated") >= target.ticks());
}

#[test]
fn observations_drain_in_order_with_their_events() {
    let mut run = run_with(vec![]);
    assert_eq!(run.step(Some(40)).expect("step"), RunOutcome::Suspended);
    let first = run.drain_observations();
    run_to_end(&mut run, None);
    let rest = run.drain_observations();
    assert_eq!(first.schema, 1);
    assert_eq!(rest.dropped, 0);
    let all: Vec<_> = first
        .observations
        .iter()
        .chain(&rest.observations)
        .collect();
    assert!(all.windows(2).all(|w| w[0].time_ns <= w[1].time_ns));
    let samples = all
        .iter()
        .filter(|o| matches!(o.point, ObservedPoint::Sample { .. }))
        .count();
    assert_eq!(samples, 301, "0 to 3 s every 10 ms");
    let events: Vec<_> = all
        .iter()
        .filter_map(|o| match &o.point {
            ObservedPoint::Event {
                tag, description, ..
            } => Some((tag.as_str(), description.as_str())),
            _ => None,
        })
        .collect();
    assert!(!events.is_empty() && events.iter().all(|e| *e == ("STATE_EVENT", "ball.y")));
    assert_eq!(run.drain_observations().observations.len(), 0);
    let json = serde_json::to_value(&rest).expect("json");
    assert!(json["observations"][0]["point"].is_string());
}
