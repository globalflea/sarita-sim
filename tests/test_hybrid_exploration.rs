// Copyright (c) 2026 the Sarita project authors

//! Exploring a hybrid model (`HybridScenario`), the Swift reference's `ExplorerKernelGateTests` gate 6
//! on its networked PID loop, with Swift's counts; and the stop check reaching
//! into a long hybrid run through the step budget.
//!
//! | Swift test (file)                                             | Rust test                                       |
//! | :------------------------------------------------------------ | :---------------------------------------------- |
//! | `singleDropsAreHarmless` (ExplorerKernelGateTests)            | `gate_6_the_natural_run_settles_and_every_single_lost_packet_is_harmless` |
//! | `twoConsecutiveDropsFail` (ExplorerKernelGateTests)           | `gate_6_two_consecutive_lost_packets_break_settling` |
//! | `topologyMatchesChooseBernoulli` (ExplorerKernelGateTests)    | `gate_6_routing_through_the_mesh_matches_choose_bernoulli` |
//! | `onlyConsecutiveDropsFail` (ExplorerKernelGateTests)          | `gate_6_every_failing_two_drop_schedule_drops_consecutive_packets` |
//! | (none: Swift checks its time limit between runs only)         | `the_stop_check_reaches_into_a_long_run`, `slicing_does_not_change_the_search` |
//!
//! Swift's `workers: 4` has no counterpart (the Rust explorer runs one schedule at a time); its reports do not depend
//! on the worker count.

#![cfg(feature = "hybrid")]

mod hybrid_monitor_support;

use hybrid_monitor_support::ms;
use hybrid_monitor_support::pid::{ActuationLink, networked_pid};
use sarita_sim::{ChoiceKind, ChoicePoint, ExplorationStrategy, ScheduleExplorer, StopReason};
use std::collections::BTreeMap;

const SEED: u64 = 11;

fn bounded(max_deviations: usize, max_choice_index: usize) -> ScheduleExplorer {
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations,
        max_choice_index,
    };
    ScheduleExplorer::new(strategy, SEED)
}

/// Every failing schedule, not minimised.
fn all_failing(max_choice_index: usize) -> ScheduleExplorer {
    let mut explorer = bounded(2, max_choice_index);
    explorer.stop_at_first = false;
    explorer.minimise = false;
    explorer
}

fn link() -> ChoicePoint {
    ChoicePoint::new(ChoiceKind::MeshDrop, "pid->plant", 2)
}

#[test]
fn gate_6_the_natural_run_settles_and_every_single_lost_packet_is_harmless() {
    let report = bounded(1, 500)
        .explore(&mut networked_pid(ActuationLink::Topology))
        .unwrap();
    assert!(report.completed && report.counterexamples.is_empty());
    // One packet per PID step at 0.1, 0.2, …, 3.0 s: 30 choices, all natural (delivered) in the natural run.
    assert_eq!((report.max_choice_index_seen, report.runs), (Some(29), 31));
    assert_eq!(
        report.sites[&link()],
        BTreeMap::from([(0, 31 * 30 - 30), (1, 30)])
    );
}

#[test]
fn gate_6_two_consecutive_lost_packets_break_settling() {
    let mut scenario = networked_pid(ActuationLink::Topology);
    let report = bounded(2, 500).explore(&mut scenario).unwrap();
    let cx = report.counterexamples.first().expect("a counterexample");
    let indices: Vec<usize> = cx.deviations.iter().map(|d| d.index).collect();
    assert_eq!(indices, [0, 1]);
    assert!(
        cx.deviations
            .iter()
            .all(|d| d.point == link() && d.outcome == 1)
    );
    let likelihood = cx.likelihood().expect("a likelihood");
    assert!((likelihood - 1e-4).abs() <= 1e-18, "{likelihood}");
    assert_eq!(cx.failure.property, "settles");
    // Packets 0 and 1 (sent at 0.1 s and 0.2 s) are lost, so the watchdog armed for 0.25 s trips and the force drops
    // to 0. From rest at x = 0.5 the plant x'' + 20x' + 50x = 0 has x(τ) = 0.5·(r₁e^{r₂τ} − r₂e^{r₁τ})/(r₁ − r₂),
    // r₁,₂ = −10 ± √50, which reaches 0.48 at τ = 46.3 ms: the first sample out of the band is at 0.30 s.
    // `◇[≤0.5 s]□[≤0.1 s]` needs a 0.1 s in-band stretch starting in the window, and the fault lasts 1 s, so it
    // first fails at the observation at 0.30 − 0.10 = 0.20 s.
    assert_eq!(cx.failure.time, Some(ms(200)));
    let replayed = ScheduleExplorer::replay(cx, &mut scenario).unwrap();
    assert_eq!(replayed.output.horizon, None, "the monitor stopped the run");
    let violation = replayed.output.violation.expect("violated");
    assert!(
        violation
            .state
            .is_some_and(|s| (0.48..=0.52).contains(&s.x))
    );
}

#[test]
fn gate_6_routing_through_the_mesh_matches_choose_bernoulli() {
    for explorer in [bounded(2, 500), all_failing(12)] {
        let via_mesh = explorer
            .explore(&mut networked_pid(ActuationLink::Topology))
            .unwrap();
        let reference = explorer
            .explore(&mut networked_pid(ActuationLink::ChooseBernoulli))
            .unwrap();
        assert_eq!(via_mesh, reference);
        assert!(!via_mesh.counterexamples.is_empty());
    }
}

#[test]
fn gate_6_every_failing_two_drop_schedule_drops_consecutive_packets() {
    let report = all_failing(12)
        .explore(&mut networked_pid(ActuationLink::Topology))
        .unwrap();
    assert!(report.completed);
    let pairs: Vec<Vec<usize>> = report
        .counterexamples
        .iter()
        .map(|cx| cx.deviations.iter().map(|d| d.index).collect())
        .collect();
    // Among packets 0…11, the consecutive pairs (i, i + 1) and nothing else.
    let expected: Vec<Vec<usize>> = (0..11).map(|i| vec![i, i + 1]).collect();
    assert_eq!(pairs, expected);
}

/// The explorer asks its stop check before each run and, through the scenario's step budget, between the slices
/// of a run: a check that says stop on its third call ends the search inside the first run, which is not counted.
#[test]
fn the_stop_check_reaches_into_a_long_run() {
    let mut scenario = networked_pid(ActuationLink::Topology);
    scenario.slice_steps = 50;
    let mut calls = 0;
    let report = bounded(1, 500)
        .explore_until(&mut scenario, &mut |progress| {
            calls += 1;
            assert_eq!(progress.runs, 0);
            calls == 3
        })
        .unwrap();
    assert_eq!(calls, 3, "once before the run, then between two slices");
    assert_eq!((report.runs, report.stop), (0, StopReason::StopRequested));
    assert!(!report.completed);
    assert!(report.summary().ends_with("not found within budget"));
}

/// Slices are invisible to the search: a tiny step budget gives the same report, counterexample and minimisation
/// included.
#[test]
fn slicing_does_not_change_the_search() {
    let explorer = bounded(2, 500);
    let whole = explorer
        .explore(&mut networked_pid(ActuationLink::Topology))
        .unwrap();
    let mut sliced = networked_pid(ActuationLink::Topology);
    sliced.slice_steps = 7;
    let mut slices = 0;
    let report = explorer
        .explore_until(&mut sliced, &mut |_| {
            slices += 1;
            false
        })
        .unwrap();
    assert_eq!(report, whole);
    assert!(
        slices > report.runs + report.minimisation_runs,
        "{slices} checks"
    );
}
