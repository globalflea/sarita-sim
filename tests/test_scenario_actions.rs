// Copyright (c) 2026 the Sarita project authors

//! The `stop` and `cancel` actions and `delay_s`: a stop ends the run early and `step` resumes it to the same end
//! state as a run without the stop; a cancel removes the pending events of its tag, including those scheduled
//! earlier in the same action list.

#![cfg(feature = "scenario")]

mod scenario_support;

use sarita_sim::scenario::{ObservedPoint, RunOutcome, ScenarioRun};
use scenario_support::{ball_scenario, run_to_end};
use serde_json::{Value, json};

fn ball() -> Value {
    ball_scenario(
        json!({ "until_us": 2000000, "sample_interval_us": 10000 }),
        true,
    )
}

fn tags(run: &mut ScenarioRun) -> Vec<(u64, String)> {
    run.drain_observations()
        .observations
        .into_iter()
        .filter_map(|o| match o.point {
            ObservedPoint::Event { tag, .. } => Some((o.time_ns / 1000, tag)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_stop_action_ends_the_run_early_and_step_resumes_it_to_the_same_end() {
    let mut plain = ScenarioRun::from_json(&ball().to_string()).expect("scenario");
    assert_eq!(run_to_end(&mut plain, None), RunOutcome::Finished);
    let mut doc = ball();
    doc["events"] =
        json!([{ "at_us": 750000, "tag": "KICK" }, { "at_us": 1000000, "tag": "HALT" }]);
    doc["on_event"]["HALT"] = json!(["stop"]);
    let mut stopped = ScenarioRun::from_json(&doc.to_string()).expect("scenario");
    assert_eq!(stopped.step(None).expect("step"), RunOutcome::Stopped);
    assert_eq!(stopped.time().ticks(), 1_000_000_000);
    assert_eq!(stopped.summary().status.as_deref(), Some("stopped"));
    assert_eq!(run_to_end(&mut stopped, Some(31)), RunOutcome::Finished);
    assert_eq!(
        stopped.series("ball", "y").expect("y"),
        plain.series("ball", "y").expect("y")
    );
}

#[test]
fn cancel_removes_pending_events_of_its_tag_and_ones_just_scheduled() {
    let mut doc = ball();
    doc["events"] = json!([{ "at_us": 750000, "tag": "KICK" }, { "at_us": 500000, "tag": "CALM" }]);
    doc["on_event"]["CALM"] = json!([
        { "schedule": { "tag": "KICK", "delay_s": { "const": 0.1 } } },
        { "cancel": { "tag": "KICK" } },
        { "schedule": { "tag": "LATE", "delay_s": { "mul": [{ "const": 0.25 }, { "const": 2.0 }] } } }
    ]);
    let mut run = ScenarioRun::from_json(&doc.to_string()).expect("scenario");
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    let events: Vec<(u64, String)> = tags(&mut run)
        .into_iter()
        .filter(|e| e.1 != "STATE_EVENT")
        .collect();
    assert_eq!(
        events,
        vec![
            (500_000, "CALM".to_string()),
            (1_000_000, "LATE".to_string())
        ]
    );
}
