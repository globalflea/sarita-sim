// Copyright (c) 2026 the Sarita project authors

//! Trace validation of the hybrid boundary loop against `HybridBoundaryLoopTrace.tla` of the Swift
//! reference: the scenarios Swift recorded, re-run on the Rust bridge with its loop trace on, written as TLA+ data
//! modules `HybridBoundaryLoopTraceData_rs_<name>.tla` in `tests/traces/` (checked with TLC by
//! `tests/traces/check-traces.sh`, outcomes in `expected_rs.txt`). Every scenario is deterministic and the same as
//! Swift's, so its records must equal the Swift-recorded module's field for field (`tests/traces/swift/`, verbatim
//! copies, frozen reference of 2026-11-16). Regenerate:
//! `SARITA_SIM_WRITE_TRACES=1 cargo test --features hybrid --test test_hybrid_loop_trace`
//!
//! | Swift test | Rust test (module) |
//! | :--- | :--- |
//! | `HybridRecordedTraceTests.bouncingBall` | `bouncing_ball` (`rs_bouncing_ball`, `rs_tamper_missing_sample`) |
//! | `HybridRecordedTraceTests.networkedPID` | `networked_pid` (`rs_networked_pid`, `rs_tamper_sample_index`) |
//! | `HybridRecordedTraceTests.stopResume` | `stop_resume` (`rs_stop_resume`) |
//! | `HybridRecordedTraceTests.zenoPingPong` | `zeno_ping_pong` (`rs_zeno_ping_pong`) |
//! | `HybridRecordedTraceTests.keyframes` | `keyframes` (`rs_keyframes`) |
//! | `HybridRecordedTraceTests.observerStop` | `observer_stop` (`rs_observer_stop`) |
//! | `HybridRecordedTraceTests.eventInPast` | `event_in_past` (`rs_event_in_past`) |
//! | `HybridLoopTraceFidelityTests.stopResume` | `fixture_stop_resume` (`rs_fixture_stop_resume`) |
//! | `HybridLoopTraceFidelityTests.observerStop` | `fixture_observer_stop` (`rs_fixture_observer_stop`) |
//! | `HybridLoopTraceFidelityTests.zeno` | `fixture_zeno` (`rs_fixture_zeno`) |
//! | `HybridLoopTraceFidelityTests.unsupportedContinuations` | `a_continuation_that_is_not_a_resume_is_unsupported` |
//! | — | `a_run_in_slices_records_the_same_trace` (`rs_sliced_networked_pid`) |
//!
//! The ramp scenarios are in `test_hybrid_loop_trace_runs.rs`, the fixture scenarios in
//! `test_hybrid_loop_trace_fixtures.rs`; this file lists every module's expected outcome.

#![cfg(feature = "hybrid")]

mod hybrid_loop_trace;
mod hybrid_support;
mod trace_files;

use hybrid_loop_trace::*;
use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation};
use sarita_sim::hybrid::trace::HybridLoopTraceRecord;
use sarita_sim::hybrid::{HybridError, HybridRunRequest, HybridSimulation, STATE_EVENT_TAG};
use sarita_sim::{FutureEventList, SimulationClock};
use trace_files::{expected_section, write_or_compare};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

const PREFIX: &str = "HybridBoundaryLoopTraceData_rs_";

/// The modules this file writes and TLC's expected outcome for each.
const EXPECTED: [(&str, &str); 13] = [
    ("bouncing_ball", "accept"),
    ("networked_pid", "accept"),
    ("stop_resume", "accept"),
    ("zeno_ping_pong", "accept"),
    ("keyframes", "accept"),
    ("observer_stop", "accept"),
    ("event_in_past", "accept"),
    ("fixture_stop_resume", "accept"),
    ("fixture_observer_stop", "accept"),
    ("fixture_zeno", "accept"),
    ("tamper_missing_sample", "reject 4"),
    ("tamper_sample_index", "reject 2"),
    ("sliced_networked_pid", "accept"),
];

fn bouncing_ball_records(max_steps: Option<u64>) -> Result<Records> {
    let (h0, g, e) = (10.0, 9.81, 0.8);
    let mut sim = Simulation::new();
    let ball = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(|d| BouncingBall::build(d, h0, g)));
    sim.model_mut()
        .leaf_mut(ball)?
        .add_break_smaller("h", 0.0)?;
    sim.model_mut().add_root(ball, Some("ball"))?;
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    hybrid.start_loop_trace();
    let mut handler = on_event(|event: &Event, ctx| {
        if event.payload.tag != STATE_EVENT_TAG {
            return Ok(());
        }
        let d = ctx.simulation_mut().model_mut().leaf_mut(ball)?;
        let v = d.states.get_scalar("v")?;
        d.states.set_scalar("v", -e * v)?;
        d.states.set_scalar("h", 0.0)
    });
    let mut req = HybridRunRequest::new(secs(6), ms(100));
    req.max_steps = max_steps;
    let summary = loop {
        if let Some(summary) = hybrid
            .run(&req, &mut generator(), &mut handler, None)?
            .finished()
        {
            break *summary;
        }
    };
    assert_eq!(summary.state_events, 3, "impacts ≈ 1.43 s, 3.71 s, 5.54 s");
    Ok(hybrid.take_loop_trace())
}

#[test]
fn bouncing_ball() -> Result<()> {
    let records = bouncing_ball_records(None)?;
    let c = emit(
        "bouncing_ball",
        "Recorded by test_hybrid_loop_trace: bouncing ball, rk4, 6 s at 100 ms. Expected: accept.",
        &records,
        "rec_bouncing_ball",
    );
    assert!(c.crossings == 3 && c.dispatches == 3);
    // The first `integrate` with inner samples loses its last one: TLC must reject that line.
    let mut tampered = records.clone();
    let i = tampered
        .iter()
        .position(|r| matches!(r, HybridLoopTraceRecord::Integrate { samples, .. } if !samples.is_empty()))
        .expect("an integrate with samples");
    if let HybridLoopTraceRecord::Integrate { samples, .. } = &mut tampered[i] {
        samples.pop();
    }
    assert_eq!(i + 1, 4, "the expected reject line");
    let note = format!(
        "rs_bouncing_ball with an inner sample left out of line {}. Expected: reject {}.",
        i + 1,
        i + 1
    );
    emit(
        "tamper_missing_sample",
        &note,
        &tampered,
        "rec_tamper_missing_sample",
    );
    Ok(())
}

fn networked_pid_records(max_steps: Option<u64>) -> Result<Records> {
    let (sim, plant, pid) = pid_loop(false)?;
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    hybrid.start_loop_trace();
    let mut handler = pid_handlers(plant, pid);
    let mut req = HybridRunRequest::new(secs(5), ms(100));
    req.max_steps = max_steps;
    let summary = loop {
        if let Some(summary) = hybrid
            .run(&req, &mut generator(), &mut handler, None)?
            .finished()
        {
            break *summary;
        }
    };
    assert_eq!(
        summary.dispatched_events, 16,
        "PID updates at 0.3 s, 0.6 s, …, 4.8 s"
    );
    Ok(hybrid.take_loop_trace())
}

#[test]
fn networked_pid() -> Result<()> {
    let records = networked_pid_records(None)?;
    let c = emit(
        "networked_pid",
        "Recorded by test_hybrid_loop_trace: networked PID, 5 s at 100 ms. Expected: accept.",
        &records,
        "rec_networked_pid",
    );
    assert!(c.discretes == 16 && c.dispatches == 16);
    // The boundary sample at 0 claims index 1: TLC must reject line 2.
    let mut tampered = records;
    assert_eq!(
        tampered[1],
        HybridLoopTraceRecord::Sample {
            k: 0,
            stop: false,
            done: false
        }
    );
    tampered[1] = HybridLoopTraceRecord::Sample {
        k: 1,
        stop: false,
        done: false,
    };
    let note =
        "rs_networked_pid with the sample at 0 recorded as index 1 at line 2. Expected: reject 2.";
    let text = module("rs_tamper_sample_index", note, &tampered);
    write_or_compare(
        &format!("{}.tla", module_name("rs_tamper_sample_index")),
        &text,
    );
    Ok(())
}

#[test]
fn a_run_in_slices_records_the_same_trace() -> Result<()> {
    let whole = networked_pid_records(None)?;
    for budget in [1, 7, 100] {
        assert_eq!(
            networked_pid_records(Some(budget))?,
            whole,
            "budget {budget}"
        );
        assert_eq!(
            bouncing_ball_records(Some(budget))?,
            bouncing_ball_records(None)?,
            "budget {budget}"
        );
    }
    let note = "Recorded by test_hybrid_loop_trace: networked PID run in slices of 7 steps. Expected: accept.";
    emit(
        "sliced_networked_pid",
        note,
        &networked_pid_records(Some(7))?,
        "rec_networked_pid",
    );
    Ok(())
}

#[test]
fn the_expected_outcomes_are_listed() {
    let rows: Vec<String> = EXPECTED
        .iter()
        .map(|(name, outcome)| format!("{:<56}{outcome}", format!("{PREFIX}{name}")))
        .collect();
    expected_section(PREFIX, &rows);
}
