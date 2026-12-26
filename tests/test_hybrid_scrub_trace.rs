// Copyright (c) 2026 the Sarita project authors

//! Trace validation of hybrid scrubbing against `HybridScrubTrace.tla` of the Swift reference: the
//! scenarios of Swift `HybridScrubRecordedTraceTests` (stochastic choice ball, 10 ms samples, keyframes every
//! 500 ms, `dp5`, runs to 6 s) re-run on the Rust bridge with its scrub trace on, written as
//! `HybridScrubTraceData_rs_scrub_<name>.tla` in `tests/traces/` (TLC: `tests/traces/check-traces.sh`). Every scrub
//! that returns ok is compared with a fresh run to its target (`m`, `f`) and must match; every module's records
//! must equal the Swift-recorded `rec_scrub_<name>` field for field (`tests/traces/swift/`, verbatim copies).
//! Regenerate: `SARITA_SIM_WRITE_TRACES=1 cargo test --features hybrid --test 'test_hybrid_scrub_trace*'`
//!
//! | Swift test | Rust test (module) |
//! | :--- | :--- |
//! | `bouncingBall` | `bouncing_ball` (`rs_scrub_bouncing_ball`, `rs_scrub_tamper_replay_mismatch`) |
//! | `toKeyframe` | `to_keyframe` (`rs_scrub_to_keyframe`) |
//! | `twoBack` | `two_back` (`rs_scrub_two_back`) |
//! | `forward` | `forward` (`rs_scrub_forward`) |
//! | `choiceOracle` | `choice_oracle` (`rs_scrub_choice_oracle`) |
//! | `pausedScrub` | `paused_scrub` (`rs_scrub_paused_scrub`) |
//!
//! The two-caller and fixture scenarios are in `test_hybrid_scrub_trace_callers.rs`; this file lists every scrub
//! module's expected outcome.

#![cfg(feature = "hybrid")]

mod hybrid_loop_trace;
mod hybrid_scrub_trace;
mod hybrid_support;
mod trace_files;

use hybrid_scrub_trace::ball::{Traced, compare_with_swift, emit, reference, seeded, write_module};
use hybrid_scrub_trace::{Line, Recorder};
use hybrid_support::*;
use sarita_sim::hybrid::HybridError;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::{RecordingOracle, Xoshiro256StarStar};
use trace_files::expected_section;

type Result<T> = std::result::Result<T, HybridError<DynError>>;

const END: i64 = 6_000_000;
const KF: i64 = 500_000;
const PREFIX: &str = "HybridScrubTraceData_rs_";

const EXPECTED: [(&str, &str); 13] = [
    ("scrub_bouncing_ball", "accept"),
    ("scrub_to_keyframe", "accept"),
    ("scrub_two_back", "accept"),
    ("scrub_forward", "accept"),
    ("scrub_choice_oracle", "accept"),
    ("scrub_paused_scrub", "accept"),
    ("scrub_second_caller", "accept"),
    ("scrub_before_run", "accept"),
    ("fixture_nominal", "accept"),
    ("fixture_two_callers", "accept"),
    ("scrub_tamper_replay_mismatch", "reject 19"),
    ("scrub_sliced_forward", "accept"),
    ("scrub_tamper_keyframe_lkf", "reject 3"),
];

fn note(text: &str) -> String {
    format!("Recorded by test_hybrid_scrub_trace: {text} Expected: accept.")
}

fn count(lines: &[Line], op: &str) -> usize {
    lines.iter().filter(|l| l.op == op).count()
}

fn restores(lines: &[Line]) -> Vec<i64> {
    lines
        .iter()
        .filter(|l| l.op == "restore")
        .filter_map(|l| l.t)
        .collect()
}

#[test]
fn bouncing_ball() -> Result<()> {
    let mut m = Traced::new(Xoshiro256StarStar::new(7));
    m.run(END)?;
    m.scrub(2_250_000)?;
    assert_eq!(m.run(END)?.reached, us(END as u64));
    m.rec.resolve(seeded(7));
    let lines = emit(
        "scrub_bouncing_ball",
        &note("stochastic ball, 6 s, scrub to 2.25 s, continue."),
        &m.rec,
        "rec_scrub_bouncing_ball",
        END,
        KF,
    );
    assert!(count(&lines, "restore") == 1 && count(&lines, "keyframe") == 13 + 8);
    // The first scrub's model does not match a run to its target: TLC must reject that line.
    let mut tampered = lines;
    let i = tampered
        .iter()
        .position(|l| l.op == "ret" && l.m == Some(true))
        .expect("a matching scrub");
    tampered[i].m = Some(false);
    let line = i + 2;
    assert_eq!(line, 19);
    let note = format!(
        "rs_scrub_bouncing_ball with the first scrub's model not matching a run to its target. Expected: reject {line}."
    );
    write_module("scrub_tamper_replay_mismatch", &note, &tampered, END, KF);
    compare_with_swift(
        "scrub_tamper_replay_mismatch",
        &tampered,
        "rec_scrub_tamper_replay_mismatch",
        END,
        KF,
    );
    // A keyframe stamped with the wrong run position (the first, lkf 0 → 1): TLC must reject line 3.
    let mut wrong = m.rec.lines.clone();
    assert_eq!((wrong[1].op.as_str(), wrong[1].lkf), ("keyframe", Some(0)));
    wrong[1].lkf = Some(1);
    let note = "rs_scrub_bouncing_ball with the first keyframe stamped lkf 1 at line 3. Expected: reject 3.";
    write_module("scrub_tamper_keyframe_lkf", note, &wrong, END, KF);
    Ok(())
}

#[test]
fn to_keyframe() -> Result<()> {
    let mut m = Traced::new(Xoshiro256StarStar::new(11));
    m.run(END)?;
    let summary = m.scrub(2_500_000)?;
    assert!(summary.reached == us(2_500_000) && summary.dispatched_events == 0);
    m.run(END)?;
    m.rec.resolve(seeded(11));
    let lines = emit(
        "scrub_to_keyframe",
        &note("stochastic ball, 6 s, scrub to the keyframe at 2.5 s, continue."),
        &m.rec,
        "rec_scrub_to_keyframe",
        END,
        KF,
    );
    assert_eq!(restores(&lines), [2_500_000]);
    Ok(())
}

#[test]
fn two_back() -> Result<()> {
    let mut m = Traced::new(Xoshiro256StarStar::new(5));
    m.run(END)?;
    m.scrub(4_200_000)?;
    m.scrub(1_300_000)?;
    m.run(END)?;
    m.rec.resolve(seeded(5));
    let lines = emit(
        "scrub_two_back",
        &note("stochastic ball, 6 s, scrub to 4.2 s then 1.3 s, continue."),
        &m.rec,
        "rec_scrub_two_back",
        END,
        KF,
    );
    assert_eq!(restores(&lines), [4_000_000, 1_000_000]);
    Ok(())
}

fn forward(budget: Option<u64>) -> Result<Recorder> {
    let mut m = Traced::new(Xoshiro256StarStar::new(7));
    m.run(END)?;
    m.scrub_sliced(2_250_000, budget)?;
    let summary = m.scrub_sliced(END, budget)?;
    assert!(summary.reached == us(END as u64) && summary.keyframes == 8);
    m.rec.resolve(seeded(7));
    Ok(m.rec)
}

#[test]
fn forward_and_in_slices() -> Result<()> {
    let rec = forward(None)?;
    let lines = emit(
        "scrub_forward",
        &note("stochastic ball, 6 s, scrub to 2.25 s, then forward to 6 s."),
        &rec,
        "rec_scrub_forward",
        END,
        KF,
    );
    assert_eq!(restores(&lines), [2_000_000, 2_000_000]);
    let sliced = forward(Some(5))?;
    assert_eq!(
        sliced.lines, lines,
        "a scrub in slices records the same trace"
    );
    emit(
        "scrub_sliced_forward",
        &note("rs_scrub_forward with every scrub in slices of 5 steps."),
        &sliced,
        "rec_scrub_forward",
        END,
        KF,
    );
    Ok(())
}

#[test]
fn choice_oracle() -> Result<()> {
    let mut m = Traced::new(RecordingOracle::seeded(7));
    m.run(END)?;
    let full = m.oracle.log().clone();
    m.scrub(2_250_000)?;
    m.scrub(END)?;
    assert_eq!(m.oracle.log(), &full);
    m.rec
        .resolve(|target| reference(RecordingOracle::seeded(7), target));
    emit(
        "scrub_choice_oracle",
        &note("ball with a RecordingOracle, 6 s, scrub to 2.25 s, then forward to 6 s."),
        &m.rec,
        "rec_scrub_choice_oracle",
        END,
        KF,
    );
    assert!(
        m.rec
            .replays
            .iter()
            .all(|r| r.state.choice_index.unwrap_or(0) > 0)
    );
    Ok(())
}

#[test]
fn paused_scrub() -> Result<()> {
    let mut m = Traced::new(Xoshiro256StarStar::new(3));
    m.run(END)?;
    m.hybrid.clock_mut().pause();
    m.rec.pause();
    m.scrub(1_200_000)?;
    assert!(m.hybrid.clock().is_paused());
    assert_eq!(m.hybrid.clock().now(), us(1_200_000));
    m.hybrid.clock_mut().resume();
    m.rec.unpause();
    m.run(END)?;
    m.rec.resolve(seeded(3));
    let lines = emit(
        "scrub_paused_scrub",
        &note("stochastic ball, 6 s, paused, scrub to 1.2 s, resumed, continue."),
        &m.rec,
        "rec_scrub_paused_scrub",
        END,
        KF,
    );
    assert!(count(&lines, "pause") == 1 && count(&lines, "unpause") == 1);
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
