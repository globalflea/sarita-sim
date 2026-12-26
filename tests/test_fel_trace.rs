// Copyright (c) 2026 the Sarita project authors

//! Trace validation of `FutureEventList` against `FutureEventListTrace.tla` of the Swift
//! reference: recorded Rust runs written as TLA+ data modules in `tests/traces/`, which are checked
//! with TLC (`expected_rs.txt` lists the expected outcomes). These tests generate the modules and keep the
//! committed copies honest. Regenerate after a change to the list or the driver:
//! `SARITA_SIM_WRITE_TRACES=1 cargo test --test test_fel_trace`
//!
//! `tests/traces/swift/` holds verbatim copies of the Swift fixtures `FutureEventListTraceData_sample.tla` and
//! `_random_01` … `_random_20` (frozen reference of 2026-11-16): the Rust driver
//! draws from the same generator in the same order, so its records equal Swift's line for line.
//!
//! | Swift test (`FutureEventListTraceTests`) | Rust test |
//! | :--- | :--- |
//! | `emitterMatchesFixture` | `the_sample_scenario_records_the_swift_fixture` |
//! | `restoreOnlyFromLatest` | `a_restore_from_a_snapshot_other_than_the_latest_is_refused` |
//! | `randomTrace` (seeds 1–20) | `seeded_random_traces_cover_every_case_and_match_the_committed_modules` (also: records equal Swift's) |
//! | — | `the_recorder_refuses_a_time_that_is_not_a_whole_microsecond` |

mod fel_trace;
mod trace_files;

use fel_trace::{Record, TraceError, TracingFel, driver, module, module_name, record_lines};
use sarita_sim::{EventId, VirtualTime};
use std::path::PathBuf;

const OPERATIONS: usize = 200;
const SAMPLE_NOTE: &str = "Hand-made: ties, cancel of pending/fired/unknown, peek, snapshot/restore, pop on empty. \
                           Expected: accept.";
const TAMPER_NOTE: &str =
    "rs_sample with a wrong count after the cancel at line 4. Expected: reject 4.";

fn traces() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/traces")
}

fn writing() -> bool {
    std::env::var("SARITA_SIM_WRITE_TRACES").as_deref() == Ok("1")
}

/// Writes `text` (when regenerating) or compares it with the committed file.
fn write_or_compare(file: &str, text: &str) {
    let path = traces().join(file);
    if writing() {
        std::fs::write(&path, text).expect("write trace");
    } else {
        let committed = std::fs::read_to_string(&path).expect("committed trace");
        assert_eq!(text, committed, "{file} is stale: regenerate it");
    }
}

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

fn sample_records() -> Vec<Record> {
    let mut fel = TracingFel::default();
    let e1 = fel.schedule(us(2_000), 0, "1").expect("µs");
    let e2 = fel.schedule(us(1_000), 0, "2").expect("µs");
    fel.schedule(us(1_000), 0, "3").expect("µs");
    fel.cancel(e1);
    fel.peek();
    let snapshot = fel.snapshot();
    fel.pop();
    fel.cancel(e2);
    fel.cancel(EventId::from_raw(u64::MAX));
    fel.schedule(us(3_000), 0, "4").expect("µs");
    for _ in 0..3 {
        fel.pop();
    }
    fel.restore(&snapshot).expect("latest");
    fel.schedule(us(1_000), 1, "5").expect("µs");
    fel.pop();
    fel.peek();
    fel.records
}

fn sample_text() -> String {
    module("rs_sample", SAMPLE_NOTE, &sample_records())
}

#[test]
fn the_sample_scenario_records_the_swift_fixture() {
    let text = sample_text();
    let swift = std::fs::read_to_string(traces().join("swift/FutureEventListTraceData_sample.tla"))
        .expect("Swift fixture");
    // Identical apart from the module name and the note line.
    let ours: Vec<&str> = text.lines().collect();
    let theirs: Vec<&str> = swift.lines().collect();
    assert_eq!(ours.len(), theirs.len());
    assert_eq!(
        ours[0],
        "---- MODULE FutureEventListTraceData_rs_sample ----"
    );
    assert_eq!(
        theirs[0],
        "---- MODULE FutureEventListTraceData_sample ----"
    );
    assert_eq!(ours[1], theirs[1], "same note for the same scenario");
    assert_eq!(ours[2..], theirs[2..]);
    assert_eq!(record_lines(&text).len(), 17);
    assert!(text.ends_with("====\n"));
    write_or_compare(&format!("{}.tla", module_name("rs_sample")), &text);
}

#[test]
fn the_tampered_sample_differs_in_one_count() {
    let sample = sample_text();
    let good = "[op |-> \"cancel\", id |-> 1, res |-> TRUE, count |-> 2]";
    let bad = "[op |-> \"cancel\", id |-> 1, res |-> TRUE, count |-> 3]";
    assert_eq!(record_lines(&sample)[3], good, "line 4 is the first cancel");
    let tampered = sample
        .replacen(
            &module_name("rs_sample"),
            &module_name("rs_tamper_count"),
            1,
        )
        .replacen(SAMPLE_NOTE, TAMPER_NOTE, 1)
        .replacen(good, bad, 1);
    let differing = record_lines(&sample)
        .iter()
        .zip(record_lines(&tampered))
        .filter(|(a, b)| **a != *b)
        .count();
    assert_eq!(differing, 1);
    write_or_compare(
        &format!("{}.tla", module_name("rs_tamper_count")),
        &tampered,
    );
}

#[test]
fn a_restore_from_a_snapshot_other_than_the_latest_is_refused() {
    let mut fel = TracingFel::default();
    let first = fel.snapshot();
    fel.schedule(us(1_000), 0, "a").expect("µs");
    fel.snapshot();
    assert_eq!(
        fel.restore(&first),
        Err(TraceError::RestoreNotFromLatestSnapshot)
    );
    assert_eq!(fel.records.len(), 3);
}

#[test]
fn the_recorder_refuses_a_time_that_is_not_a_whole_microsecond() {
    let mut fel = TracingFel::default();
    let t = VirtualTime::from_ticks(1_500);
    assert_eq!(fel.schedule(t, 0, "x"), Err(TraceError::NotWholeMicros(t)));
    assert!(fel.records.is_empty());
    assert!(fel.base.is_empty());
}

fn random_name(seed: u64) -> String {
    format!("rs_random_{seed:02}")
}

#[test]
fn seeded_random_traces_cover_every_case_and_match_the_committed_modules() {
    for seed in 1..=20u64 {
        let (records, coverage) = driver::run(seed, OPERATIONS);
        assert!(records.len() >= OPERATIONS, "seed {seed}");
        assert!(coverage.tied_pops > 0, "seed {seed}");
        assert!(
            coverage.cancel_pending > 0 && coverage.cancel_fired > 0,
            "seed {seed}"
        );
        assert!(
            coverage.cancel_cancelled > 0 && coverage.cancel_unknown > 0,
            "seed {seed}"
        );
        assert!(
            coverage.empty_peeks > 0 && coverage.empty_pops > 0,
            "seed {seed}"
        );
        assert_eq!(
            (coverage.snapshots, coverage.restores),
            (1, 1),
            "seed {seed}"
        );
        assert_eq!(coverage.unexpected_cancel_results, 0, "seed {seed}");
        // Same seed, same trace.
        assert_eq!(driver::run(seed, OPERATIONS).0, records, "seed {seed}");

        let name = random_name(seed);
        let note = format!(
            "Recorded by Sarita Sim test_fel_trace: seeded random driver, seed {seed}, {} operations. \
             Expected: accept.",
            records.len()
        );
        let text = module(&name, &note, &records);
        let swift_file = format!("swift/{}.tla", module_name(&format!("random_{seed:02}")));
        let swift = std::fs::read_to_string(traces().join(swift_file)).expect("Swift fixture");
        assert_eq!(
            record_lines(&text),
            record_lines(&swift),
            "seed {seed}: same records as Swift"
        );
        write_or_compare(&format!("{}.tla", module_name(&name)), &text);
    }
}

#[test]
fn the_expected_outcomes_list_every_module() {
    // This test owns the `FutureEventListTraceData_*` rows of `expected_rs.txt`; other trace tests own theirs.
    let mut rows = vec![
        trace_files::row(&module_name("rs_sample"), "accept"),
        trace_files::row(&module_name("rs_tamper_count"), "reject 4"),
    ];
    for seed in 1..=20u64 {
        rows.push(trace_files::row(&module_name(&random_name(seed)), "accept"));
    }
    trace_files::expected_section("FutureEventListTraceData_", &rows);
}
