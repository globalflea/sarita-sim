// Copyright (c) 2026 the Sarita project authors

//! The request/acknowledge gate of the Swift reference (`ExplorerProtocolGateTests`), on a hand-built event loop.
//!
//! Independent references, from the model's description alone: the natural run makes 26 choices (the request at
//! t = 0, then 25 sensor readings at 0.1, 0.3, …, 4.9 s); with the request dropped, the retry at t = 1 s is choice
//! 6 (after the readings at 0.1–0.9 s); the first observation after the 3 s deadline is the reading at 3.1 s.

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint, ExplorationStrategy, ExplorerError,
    ExploringOracle, Failure, LinkProperties, Progress, ScenarioRun, ScheduleExplorer, StopReason,
    VirtualMesh, VirtualTime,
};
use std::collections::BTreeMap;

const MS: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tag {
    Request,
    Retry,
    AtServer,
    Answer,
    Timeout,
    Reading,
}

/// A client sends one request at t = 0 over a link that drops with `drop_rate` (10 ms latency); the server answers
/// over a lossless link. Without an answer after 1 s the client retries once. A sensor sends a reading every 200 ms
/// from 100 ms over its own lossy link. Invariant: a pending request is answered within 3 s. Runs to 5 s and stops
/// at the first violation.
fn request_ack(
    oracle: &mut dyn ChoiceOracle,
    drop_rate: f64,
) -> Result<ScenarioRun<()>, ChoiceError> {
    let ns = VirtualTime::from_ticks;
    let mut mesh = VirtualMesh::new(LinkProperties::new(
        ns(10 * MS),
        VirtualTime::ZERO,
        drop_rate,
    ));
    mesh.set_link(
        "server",
        "client",
        LinkProperties::new(ns(10 * MS), VirtualTime::ZERO, 0.0),
    );
    let mut events: BTreeMap<(u64, u8, u64), Tag> = BTreeMap::new();
    let mut sequence = 0;
    let mut schedule =
        |events: &mut BTreeMap<(u64, u8, u64), Tag>, at: u64, priority: u8, tag: Tag| {
            events.insert((at, priority, sequence), tag);
            sequence += 1;
        };
    schedule(&mut events, 0, 0, Tag::Request);
    for k in 0..25 {
        schedule(&mut events, (100 + 200 * k) * MS, 0, Tag::Reading);
    }
    let (mut pending_since, mut retries) = (None::<u64>, 0);
    while let Some(((t, _, _), tag)) = events.pop_first() {
        if t > 5_000 * MS {
            break;
        }
        match tag {
            Tag::Request | Tag::Retry => {
                pending_since.get_or_insert(t);
                let routing = mesh.route("client", "server", ns(t), oracle)?;
                if let Some(arrival) = routing.arrival() {
                    schedule(&mut events, arrival.ticks(), 0, Tag::AtServer);
                }
                schedule(&mut events, t + 1_000 * MS, 0, Tag::Timeout);
            }
            Tag::AtServer => {
                if let Some(arrival) = mesh.route("server", "client", ns(t), oracle)?.arrival() {
                    schedule(&mut events, arrival.ticks(), 0, Tag::Answer);
                }
            }
            Tag::Answer => pending_since = None,
            Tag::Timeout => {
                if pending_since.is_some() && retries < 1 {
                    retries += 1;
                    schedule(&mut events, t, 1, Tag::Retry);
                }
            }
            Tag::Reading => {
                mesh.route("sensor", "server", ns(t), oracle)?;
            }
        }
        if pending_since.is_some_and(|since| t - since > 3_000 * MS) {
            let failure =
                Failure::new("answered within 3 s", format!("pending at t={t}ns")).at(ns(t));
            return Ok(ScenarioRun::failed((), failure));
        }
    }
    Ok(ScenarioRun::passed(()))
}

fn scenario(
    drop_rate: f64,
) -> impl FnMut(&mut dyn ChoiceOracle) -> Result<ScenarioRun<()>, ChoiceError> {
    move |oracle: &mut dyn ChoiceOracle| request_ack(oracle, drop_rate)
}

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

#[test]
fn natural_run_passes_and_delivers_at_all_26_choices() {
    let report = bounded(0).explore(&mut scenario(0.01)).unwrap();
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

#[test]
fn one_deviation_completes_after_1_plus_26_runs() {
    let report = bounded(1).explore(&mut scenario(0.01)).unwrap();
    assert!(report.completed && report.counterexamples.is_empty());
    assert_eq!((report.runs, report.stop), (27, StopReason::Finished));
    assert_eq!(
        report.coverage,
        "every schedule with ≤ 1 deviation at choice indices < 500"
    );
    assert_eq!(
        report.summary(),
        "every schedule with ≤ 1 deviation at choice indices < 500: no violation"
    );
}

#[test]
fn two_deviations_find_request_and_retry_dropped_and_the_json_replays() {
    let report = bounded(2).explore(&mut scenario(0.01)).unwrap();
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
            .all(|d| d.point == link("client->server") && d.outcome == 1 && d.natural == 0)
    );
    assert!((cx.likelihood().unwrap() - 1e-4).abs() <= 1e-18);
    assert_eq!(cx.failure.property, "answered within 3 s");
    assert_eq!(cx.failure.time, Some(VirtualTime::from_ticks(3_100 * MS)));
    // The request, 5 readings to 0.9 s, the retry, 11 readings from 1.1 to 3.1 s.
    assert_eq!(cx.log.entries.len(), 18);
    assert!(cx.minimal);
    assert!(
        report
            .coverage
            .ends_with("stopped at the first counterexample (schedule 32)")
    );

    let decoded = sarita_sim::Counterexample::decoded(&cx.encoded().unwrap()).unwrap();
    assert_eq!(&decoded, cx);
    let replayed = ScheduleExplorer::replay(&decoded, &mut scenario(0.01)).unwrap();
    assert_eq!(replayed.failure, cx.failure);
}

#[test]
fn replaying_against_a_changed_model_fails_loudly() {
    let report = bounded(2).explore(&mut scenario(0.01)).unwrap();
    let cx = &report.counterexamples[0];
    // With reliable links the model makes no choices: no failure, log unread.
    let error = ScheduleExplorer::replay(cx, &mut scenario(0.0)).unwrap_err();
    assert!(
        matches!(error, ExplorerError::ReplayMismatch { .. }),
        "{error:?}"
    );
}

#[test]
fn identical_reports_when_explored_twice() {
    for stop_at_first in [true, false] {
        let mut explorer = bounded(2);
        explorer.stop_at_first = stop_at_first;
        explorer.max_runs = (!stop_at_first).then_some(150);
        let first = explorer.explore(&mut scenario(0.01)).unwrap();
        let second = explorer.explore(&mut scenario(0.01)).unwrap();
        assert_eq!(first, second);
        if !stop_at_first {
            // Only the request and its retry dropped together fail, so below 150 only schedule 32 does.
            assert_eq!((first.runs, first.completed), (150, false));
            assert_eq!(first.stop, StopReason::MaxRuns(150));
            let schedules: Vec<usize> = first.counterexamples.iter().map(|c| c.schedule).collect();
            assert_eq!(schedules, [32]);
        }
    }
}

#[test]
fn a_random_counterexample_shrinks_to_exactly_the_two_essential_drops() {
    let random = ExplorationStrategy::Random {
        runs: 50,
        flip_probability: 0.5,
        seeds: None,
    };
    let mut explorer = ScheduleExplorer::new(random, 7);
    explorer.minimise = false;
    let raw = explorer.explore(&mut scenario(0.01)).unwrap();
    let cx = raw
        .counterexamples
        .first()
        .expect("a random counterexample");
    assert!(
        cx.deviations.len() >= 5,
        "{} deviations",
        cx.deviations.len()
    );
    assert!(!raw.completed && raw.minimisation_runs == 0 && !cx.minimal);

    let shrunk = ScheduleExplorer::minimise(cx, &mut scenario(0.01), &mut |_| false).unwrap();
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
    assert_eq!(
        small.failure.time,
        Some(VirtualTime::from_ticks(3_100 * MS))
    );
    assert_eq!(
        (small.schedule, &small.failure.property),
        (cx.schedule, &cx.failure.property)
    );
    ScheduleExplorer::replay(small, &mut scenario(0.01)).unwrap();

    // Independently: forcing either drop alone (by occurrence) passes.
    for keep in 0..2 {
        let forced = BTreeMap::from([((link("client->server"), keep), 1)]);
        let mut oracle = ExploringOracle::keyed(7, forced);
        assert_eq!(request_ack(&mut oracle, 0.01).unwrap().failure, None);
    }

    explorer.minimise = true;
    let automatic = explorer.explore(&mut scenario(0.01)).unwrap();
    assert_eq!(automatic.counterexamples[0].deviations, small.deviations);
    assert_eq!(automatic.minimisation_runs, shrunk.runs);
}

#[test]
fn a_stopped_minimisation_returns_a_failing_schedule_marked_not_minimal() {
    let random = ExplorationStrategy::Random {
        runs: 50,
        flip_probability: 0.5,
        seeds: None,
    };
    let mut explorer = ScheduleExplorer::new(random, 7);
    explorer.minimise = false;
    let cx = explorer
        .explore(&mut scenario(0.01))
        .unwrap()
        .counterexamples
        .remove(0);
    let mut stop = |p: &Progress| p.minimisation_runs >= 3;
    let shrunk = ScheduleExplorer::minimise(&cx, &mut scenario(0.01), &mut stop).unwrap();
    assert_eq!(shrunk.runs, 3);
    assert!(!shrunk.counterexample.minimal);
    ScheduleExplorer::replay(&shrunk.counterexample, &mut scenario(0.01)).unwrap();
}

#[test]
fn a_counterexample_whose_deviations_do_not_match_its_log_is_rejected() {
    let mut cx = bounded(2)
        .explore(&mut scenario(0.01))
        .unwrap()
        .counterexamples
        .remove(0);
    cx.deviations[1].index = 99;
    let error = ScheduleExplorer::minimise(&cx, &mut scenario(0.01), &mut |_| false).unwrap_err();
    assert!(
        matches!(error, ExplorerError::InvalidCounterexample(_)),
        "{error:?}"
    );
}
