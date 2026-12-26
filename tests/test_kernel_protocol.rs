// Copyright (c) 2026 the Sarita project authors

//! The Swift reference's `ExplorerProtocolGateTests` and `ExploringOracleTests.budgets`, on the
//! request/acknowledge model of `ExplorerFixtures.requestAck` run as a [`DevsScenario`] (event list, monitor),
//! with Swift's expected counts. `tests/test_explorer_protocol.rs` runs the same gates on a hand-built loop.
//!
//! Independent references, from the model's description alone: the natural run makes 26 choices (the request at
//! t = 0, then 25 sensor readings at 0.1, 0.3, …, 4.9 s); with the request dropped, the retry at t = 1 s is choice
//! 6 (after the readings at 0.1–0.9 s); the first observation after the 3 s deadline is the reading at 3.1 s, the
//! 20th event of that run (the request, 5 readings, the timeout and the retry at 1 s, 5 readings, the timeout at
//! 2 s, 5 readings, then 3.1 s), so the witness is observation 19 with 18 choices made.

mod kernel_fixtures;

use kernel_fixtures::{ms, request_ack, request_ack_model};
use sarita_sim::{
    ChoiceKind, ChoicePoint, Counterexample, ExplorationStrategy, ExploringOracle,
    ScheduleExplorer, StopReason,
};
use std::collections::BTreeMap;

fn bounded(k: usize) -> ScheduleExplorer {
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations: k,
        max_choice_index: 500,
    };
    ScheduleExplorer::new(strategy, 7)
}

fn link(site: &str) -> ChoicePoint {
    ChoicePoint::new(ChoiceKind::MeshDrop, site, 2)
}

/// Swift `naturalRunPasses`.
#[test]
fn gate_1_the_natural_run_passes_and_delivers_at_all_26_choices() {
    let report = bounded(0).explore(&mut request_ack(0.01)).unwrap();
    assert!(report.completed && report.counterexamples.is_empty());
    assert_eq!((report.runs, report.max_choice_index_seen), (1, Some(25)));
    assert_eq!(
        report.sites[&link("client->server")],
        BTreeMap::from([(0, 1)])
    );
    assert_eq!(
        report.sites[&link("sensor->server")],
        BTreeMap::from([(0, 25)])
    );
}

/// Swift `oneDeviationCompletes` (Swift's `schedules` equals `runs`; Rust reports `runs` only).
#[test]
fn gate_1_one_deviation_completes_after_1_plus_26_runs() {
    let report = bounded(1).explore(&mut request_ack(0.01)).unwrap();
    assert!(report.completed && report.counterexamples.is_empty());
    assert_eq!(report.runs, 27);
    let coverage = "every schedule with ≤ 1 deviation at choice indices < 500";
    assert_eq!(report.coverage, coverage);
    assert_eq!(report.summary(), format!("{coverage}: no violation"));
}

/// Swift `twoDeviationsFindTheDeadlock`.
#[test]
fn gate_1_two_deviations_find_request_and_retry_dropped_and_the_json_replays() {
    let report = bounded(2).explore(&mut request_ack(0.01)).unwrap();
    assert!(!report.completed);
    assert_eq!(report.counterexamples.len(), 1);
    let cx = &report.counterexamples[0];
    // Level 2 starts at schedule 27 with {0, 1}; {0, 6} (request and retry) is the sixth.
    assert_eq!((cx.schedule, report.runs), (32, 33));
    assert_eq!(report.stop, StopReason::Counterexample { schedule: 32 });
    let indices: Vec<usize> = cx.deviations.iter().map(|d| d.index).collect();
    assert_eq!(indices, [0, 6]);
    assert!(
        cx.deviations
            .iter()
            .all(|d| { d.point == link("client->server") && d.outcome == 1 && d.natural == 0 })
    );
    assert!((cx.likelihood().unwrap() - 1e-4).abs() <= 1e-18);
    assert_eq!(cx.failure.property, "answered within 3 s");
    assert_eq!(cx.failure.time, Some(ms(3_100)));
    assert!(
        report
            .coverage
            .contains("stopped at the first counterexample (schedule 32)")
    );
    // Choices up to the witness: the request, 5 readings to 0.9 s, the retry, 11 readings from 1.1 to 3.1 s.
    assert_eq!(cx.log.entries.len(), 18);

    let decoded = Counterexample::decoded(&cx.encoded().unwrap()).unwrap();
    assert_eq!(&decoded, cx);
    let replayed = ScheduleExplorer::replay(&decoded, &mut request_ack(0.01)).unwrap();
    let violation = replayed.output.violation.expect("the replay fails");
    assert_eq!(replayed.failure, cx.failure);
    assert_eq!(
        (violation.witness.index, violation.witness.time),
        (19, ms(3_100))
    );
    assert_eq!(violation.witness.choice_index, Some(18));
    assert!((violation.witness.margin - (3.0 - 3.1)).abs() <= 1e-12);
    // The witness carries the state there: pending since t = 0, observed at 3.1 s.
    let state = violation.state.expect("state at the witness");
    assert_eq!((state.pending_since, state.now), (Some(ms(0)), ms(3_100)));
}

/// Swift `replayDetectsAChangedModel`.
#[test]
fn replaying_against_a_changed_model_fails_loudly() {
    let report = bounded(2).explore(&mut request_ack(0.01)).unwrap();
    // With reliable links the model makes no choices at all: no violation, log unread.
    assert!(ScheduleExplorer::replay(&report.counterexamples[0], &mut request_ack(0.0)).is_err());
}

/// Swift `independentOfWorkers(stopAtFirst:)`: Rust runs on one thread, so the gate is that two explorations give
/// identical reports, with Swift's expected counts.
#[test]
fn gate_4_identical_reports_and_counterexamples() {
    for stop_at_first in [true, false] {
        let mut explorer = bounded(2);
        explorer.stop_at_first = stop_at_first;
        explorer.max_runs = (!stop_at_first).then_some(150);
        let first = explorer.explore(&mut request_ack(0.01)).unwrap();
        assert_eq!(first, explorer.explore(&mut request_ack(0.01)).unwrap());
        if !stop_at_first {
            // Only the request and its retry dropped together fail, so below 150 only schedule 32 does.
            assert_eq!((first.runs, first.completed), (150, false));
            let schedules: Vec<usize> = first.counterexamples.iter().map(|c| c.schedule).collect();
            assert_eq!(schedules, [32]);
        }
    }
}

/// Swift `minimisationFindsTheEssentialDrops`.
#[test]
fn gate_7_a_random_counterexample_shrinks_to_exactly_the_two_essential_drops() {
    let random = ExplorationStrategy::Random {
        runs: 50,
        flip_probability: 0.5,
        seeds: None,
    };
    let mut explorer = ScheduleExplorer::new(random, 7);
    explorer.minimise = false;
    let raw = explorer.explore(&mut request_ack(0.01)).unwrap();
    let cx = raw
        .counterexamples
        .first()
        .expect("a random counterexample");
    assert!(
        cx.deviations.len() >= 5,
        "{} deviations",
        cx.deviations.len()
    );
    assert!(!raw.completed && raw.minimisation_runs == 0);

    let shrunk = ScheduleExplorer::minimise(cx, &mut request_ack(0.01), &mut |_| false).unwrap();
    let small = &shrunk.counterexample;
    assert!(shrunk.runs > 0 && small.minimal);
    let indices: Vec<usize> = small.deviations.iter().map(|d| d.index).collect();
    assert_eq!(indices, [0, 6]);
    assert!(
        small
            .deviations
            .iter()
            .all(|d| d.point == link("client->server") && d.outcome == 1)
    );
    assert_eq!(small.failure.property, cx.failure.property);
    assert_eq!(small.failure.time, Some(ms(3_100)));
    assert_eq!(small.schedule, cx.schedule);
    ScheduleExplorer::replay(small, &mut request_ack(0.01)).unwrap();

    explorer.minimise = true;
    let automatic = explorer.explore(&mut request_ack(0.01)).unwrap();
    assert_eq!(automatic.counterexamples[0].deviations, small.deviations);
    assert_eq!(automatic.minimisation_runs, shrunk.runs);
}

/// Swift `ExploringOracleTests.budgets`: a stop check that stops at once (Swift: `timeLimit: .zero`) runs nothing
/// and says so; re-seeding uses the seed list. (Swift's `workers: 0` check has no Rust counterpart.)
#[test]
fn budgets_a_stop_at_once_runs_nothing_and_reseeding_uses_the_seed_list() {
    let none = bounded(2)
        .explore_until(&mut request_ack(0.01), &mut |_| true)
        .unwrap();
    assert!(!none.completed && none.runs == 0);
    assert!(
        none.summary()
            .ends_with("not complete: stopped by the caller after 0 runs: not found within budget"),
        "{}",
        none.summary()
    );
    let strategy = ExplorationStrategy::Random {
        runs: 6,
        flip_probability: 0.0,
        seeds: Some(vec![1, 2, 3]),
    };
    let reseeded = ScheduleExplorer::new(strategy, 7)
        .explore(&mut request_ack(0.01))
        .unwrap();
    assert!(!reseeded.completed && reseeded.runs == 6);
    assert_eq!(
        reseeded.coverage,
        "6 random runs (flip probability 0, 3 seeds)"
    );
}

/// Forcing either drop alone (by occurrence) passes: the two drops are both essential (independent of ddmin).
#[test]
fn either_drop_alone_is_harmless() {
    for keep in 0..2 {
        let forced = BTreeMap::from([((link("client->server"), keep), 1)]);
        let mut oracle = ExploringOracle::keyed(7, forced);
        let run = request_ack(0.01).run_once(&mut oracle).unwrap();
        assert_eq!(run.violation, None);
        assert_eq!(run.horizon, Some(request_ack_model(0.01).until));
    }
}
