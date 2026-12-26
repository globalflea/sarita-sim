// Copyright (c) 2026 the Sarita project authors

//! The sizes of the Swift-recorded fixtures in `tests/fixtures/swift/`, pinned. Each
//! `parity_*.rs` test pins its number of cases; inside a case some lists are only checked against a count recorded in
//! the same case (`values` vs `count`, `arrivals_us` vs `count`) or not at all (a verdict's trace), so a fixture
//! reduced consistently would still pass there. This test pins those inner sizes, as recorded by Swift's exporter.
//! The other families are pinned in their own tests: `generator` (64 words per case), `clock_and_time` (55 cases,
//! the clock script's 19 steps), `queueing` (the call scripts).

mod parity;

use parity::array_at;

/// The length of `key` in every case of `family`.
fn lengths(family: &str, key: &str) -> Vec<usize> {
    parity::load(family)
        .cases
        .iter()
        .map(|c| array_at(c, key).len())
        .collect()
}

#[test]
fn distribution_samples_are_pinned() {
    let fixture = parity::load("distributions");
    let total: usize = lengths("distributions", "values").iter().sum();
    let normals: usize = fixture
        .cases
        .iter()
        .filter(|c| c["distribution"] == "normal")
        .map(|c| array_at(c, "values").len())
        .sum();
    assert_eq!((total, normals), (9_003, 1_801));
}

#[test]
fn mesh_arrivals_are_pinned() {
    assert_eq!(lengths("mesh", "arrivals_us"), [100; 8]);
}

#[test]
fn choice_log_outcomes_are_pinned() {
    assert_eq!(lengths("choice_logs", "outcomes"), [50, 11, 8]);
}

#[test]
fn verdict_traces_are_pinned() {
    let total: usize = lengths("verdicts", "trace").iter().sum();
    assert_eq!(total, 1_593);
}
