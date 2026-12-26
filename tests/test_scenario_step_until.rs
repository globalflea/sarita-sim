// Copyright (c) 2026 the Sarita project authors

//! `ScenarioRun::step_until` and `sarita_sim_hybrid_step_until`: targets between samples
//! stop at the last sample time before them, so stepping the kicked bouncing ball to its end through targets
//! between samples, on samples, on its event and keyframes and past the end gives the same series, event log and
//! keyframes, bit for bit, as one `step` (pacing cannot change results); a suspended run is continued to the time it
//! started towards; a target with no sample time after the clock does nothing; a partial µs is refused.

#![cfg(feature = "ffi")]

mod scenario_support;

use sarita_core::ffi::{SaritaStatus, sarita_last_error_detail_json, sarita_string_free};
use sarita_sim::VirtualTime;
use sarita_sim::ffi::*;
use sarita_sim::scenario::{RunOutcome, ScenarioRun};
use scenario_support::{ball_scenario, networked_pid_scenario, record, run_to_end, same_bits};
use serde_json::{Value, json};
use std::ffi::{CStr, CString};

fn ball() -> String {
    let run =
        json!({ "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000 });
    ball_scenario(run, true).to_string()
}

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("time")
}

/// Steps `doc` through `targets` (µs, with the time each must reach), then to its end, and checks it against one
/// `step`: store times, every stored series, the dispatched events and the keyframes, bit for bit.
fn pieces_equal_one_step(doc: &str, systems: &[&str], targets: &[(u64, u64)]) {
    let mut reference = ScenarioRun::from_json(doc).expect("scenario");
    assert_eq!(run_to_end(&mut reference, None), RunOutcome::Finished);
    let keyframes = reference.keyframe_times();
    let expected = record(&mut reference, systems);

    let mut run = ScenarioRun::from_json(doc).expect("scenario");
    for &(target, reached) in targets {
        let mut outcome = RunOutcome::Suspended;
        while outcome == RunOutcome::Suspended {
            outcome = run.step_until(us(target), Some(37)).expect("step_until");
        }
        assert_eq!((outcome, run.time()), (RunOutcome::Finished, us(reached)));
    }
    assert_eq!(run_to_end(&mut run, Some(37)), RunOutcome::Finished);
    assert_eq!(run.keyframe_times(), keyframes);
    let pieces = record(&mut run, systems);
    assert_eq!(pieces.events, expected.events);
    same_bits("time", &pieces.time, &expected.time).unwrap();
    assert_eq!(pieces.series.len(), expected.series.len());
    for (a, b) in pieces.series.iter().zip(&expected.series) {
        same_bits(&a.0, &a.1, &b.1).unwrap();
    }
}

#[test]
fn stepping_to_the_end_in_pieces_equals_one_step() {
    // Between samples, on a sample, on the kick (750 ms), on a keyframe, then past the end.
    let targets = [
        (123_457, 120_000),
        (125_000, 120_000),
        (250_000, 250_000),
        (750_000, 750_000),
        (1_000_000, 1_000_000),
        (1_999_999, 1_990_000),
        (9_000_000, 3_000_000),
    ];
    pieces_equal_one_step(&ball(), &["ball"], &targets);
    // An adaptive solver (its step size carries across samples).
    let run = json!({ "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000,
        "solver": { "kind": "dp5", "absolute_error": 1e-6, "relative_error": 1e-6, "dense_output": false } });
    let dp5 = ball_scenario(run, true).to_string();
    pieces_equal_one_step(&dp5, &["ball"], &targets[..6]);
    // Discrete systems and events scheduled by them (100 ms samples).
    let pid = networked_pid_scenario().to_string();
    let targets = [
        (150_000, 100_000),
        (1_234_567, 1_200_000),
        (4_999_999, 4_900_000),
    ];
    pieces_equal_one_step(&pid, &["plant", "pid"], &targets);
}

#[test]
fn a_suspended_run_goes_on_to_its_own_target_first() {
    let mut run = ScenarioRun::from_json(&ball()).expect("scenario");
    assert_eq!(
        run.step_until(us(500_000), Some(3)).expect("step_until"),
        RunOutcome::Suspended
    );
    // A later target while suspended: the pending run is finished at 500 ms first.
    let mut outcome = RunOutcome::Suspended;
    while outcome == RunOutcome::Suspended {
        outcome = run.step_until(us(800_000), None).expect("step_until");
    }
    assert_eq!((outcome, run.time()), (RunOutcome::Finished, us(500_000)));
    assert_eq!(
        run.step_until(us(800_000), None).expect("step_until"),
        RunOutcome::Finished
    );
    assert_eq!(run.time(), us(800_000));
    // At or before the clock: nothing to do.
    for target in [0, 500_000, 800_000, 809_999] {
        assert_eq!(
            run.step_until(us(target), None).expect("noop"),
            RunOutcome::Finished
        );
        assert_eq!(run.time(), us(800_000));
    }
    // `step` after a `step_until` that is suspended continues to that target too.
    assert_eq!(
        run.step_until(us(900_000), Some(2)).expect("step_until"),
        RunOutcome::Suspended
    );
    while run.step(None).expect("step") == RunOutcome::Suspended {}
    assert_eq!(run.time(), us(900_000));
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    assert_eq!(run.time(), run.until());
    let error = run
        .step_until(VirtualTime::from_ticks(1), None)
        .expect_err("not whole µs");
    assert_eq!(error.kind(), "not_whole_micros");
}

#[test]
fn the_c_signature_steps_until_and_refuses_partial_micros() {
    let doc = CString::new(ball()).expect("C string");
    let mut sim = std::ptr::null_mut();
    let mut status = SaritaSimRunStatus::Suspended;
    // SAFETY: NUL-terminated document, writable outs, live handle until freed once.
    unsafe {
        assert_eq!(
            sarita_sim_hybrid_create(doc.as_ptr(), &raw mut sim),
            SaritaStatus::Ok
        );
        assert_eq!(
            sarita_sim_hybrid_step_until(sim, 1_000_000_000, 0, &raw mut status),
            SaritaStatus::Ok
        );
        assert_eq!(status, SaritaSimRunStatus::Finished);
        let mut t = 0;
        assert_eq!(sarita_sim_hybrid_time(sim, &raw mut t), SaritaStatus::Ok);
        assert_eq!(t, 1_000_000_000);
        assert_eq!(
            sarita_sim_hybrid_step_until(sim, 1_000_000_500, 0, &raw mut status),
            SaritaStatus::InvalidArgument
        );
        let detail = sarita_last_error_detail_json();
        let text = CStr::from_ptr(detail).to_str().expect("UTF-8").to_string();
        sarita_string_free(detail);
        let detail: Value = serde_json::from_str(&text).expect("detail");
        assert_eq!(detail["kind"], "not_whole_micros");
        assert_eq!(
            sarita_sim_hybrid_step_until(sim, 1_000_000_000, 0, std::ptr::null_mut()),
            SaritaStatus::NullPointer
        );
        assert_eq!(
            sarita_sim_hybrid_step_until(std::ptr::null_mut(), 0, 0, &raw mut status),
            SaritaStatus::NullPointer
        );
        assert_eq!(sarita_sim_hybrid_free(sim), SaritaStatus::Ok);
    }
}
