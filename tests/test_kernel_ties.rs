// Copyright (c) 2026 the Sarita project authors

//! Exploration of the event-list kernel: the Swift reference's `ExplorerKernelGateTests` gate 5 (tie order) as a
//! [`DevsScenario`], offline formulas and [`ExplorationProperties::judge`], and the clock defect the port fixes
//! (Swift's DEVS scenario pops and handles events whatever time the clock reached).

mod kernel_fixtures;

use kernel_fixtures::{file_scenario, ms, request_ack_model, secs};
use sarita_sim::verification::{SimProperty, TemporalFormula as F, TraceSample};
use sarita_sim::{
    ChoiceError, ChoiceKind, ChoicePoint, Counterexample, Deviation, DevsScenario,
    ExplorationProperties, ExplorationStrategy, ExploringOracle, KernelScenarioError, MonitoredRun,
    ScheduleExplorer, SimError, SimulationClock, VirtualTime, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

fn bounded(k: usize, seed: u64) -> ScheduleExplorer {
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations: k,
        max_choice_index: 500,
    };
    ScheduleExplorer::new(strategy, seed)
}

/// Swift `tieOrderBug`: not found under FIFO, found when ties are choice points.
#[test]
fn gate_5_the_tie_order_bug_is_found_only_when_ties_are_choice_points() {
    let explorer = bounded(2, 2);
    let fifo = explorer.explore(&mut file_scenario(false)).unwrap();
    assert!(fifo.completed && fifo.counterexamples.is_empty());
    assert_eq!(fifo.runs, 4, "the two pings only: 1 + 2 + 1");
    assert!(!fifo.sites.keys().any(|p| p.kind == ChoiceKind::TieBreak));

    let ties = explorer.explore(&mut file_scenario(true)).unwrap();
    let cx = ties.counterexamples.first().expect("the tie-order bug");
    // Choices: ping, ping, the 3-way tie (natural 0 = OPEN), then the 2-way tie between LOG and WRITE.
    let tie = ChoicePoint::new(ChoiceKind::TieBreak, "t=1000000µs/p=0", 3);
    let expected = Deviation {
        index: 2,
        point: tie,
        outcome: 2,
        natural: 0,
        probability: None,
    };
    assert_eq!(cx.deviations, [expected]);
    assert_eq!(cx.likelihood(), None);
    assert_eq!(cx.failure.time, Some(secs(1)));
    assert_eq!(cx.failure.property, "no write before open");
    // 1 natural + ping, ping, tie → LOG, tie → WRITE (fails, schedule 4).
    assert_eq!(cx.schedule, 4);
    let decoded = Counterexample::decoded(&cx.encoded().unwrap()).unwrap();
    let replayed = ScheduleExplorer::replay(&decoded, &mut file_scenario(true)).unwrap();
    // Observations: ping, ping, WRITE (the first tie took it) → witness 2 with 3 choices, one blind write.
    let violation = replayed.output.violation.expect("the replay fails");
    assert_eq!(
        (violation.witness.index, violation.witness.choice_index),
        (2, Some(3))
    );
    assert_eq!(violation.state, Some(1));
    assert_eq!(cx.log.entries.len(), 3);
}

/// Offline formulas are checked on the kept trace with the horizon `until`; their log runs to the end of the run.
#[test]
fn offline_formulas_fail_a_run_only_when_violated() {
    let pending = || {
        F::atom(SimProperty::boolean(
            "pending",
            |s: &kernel_fixtures::ProtocolState| s.pending_since.is_some(),
        ))
    };
    let answered = F::always(F::implies(
        pending(),
        F::eventually_within(secs(3), F::negated(pending())),
    ));
    let eventually_quiet = F::eventually(F::negated(pending()));
    let properties = ExplorationProperties {
        formulas: vec![
            ("eventually quiet".to_owned(), eventually_quiet),
            ("answered within 3 s".to_owned(), answered),
        ],
        ..ExplorationProperties::default()
    };
    let mut scenario = DevsScenario::new("offline", properties, || Ok(request_ack_model(0.01)));
    let report = bounded(2, 7).explore(&mut scenario).unwrap();
    let cx = &report.counterexamples[0];
    let indices: Vec<usize> = cx.deviations.iter().map(|d| d.index).collect();
    assert_eq!((cx.schedule, indices), (32, vec![0, 6]));
    // The request at t = 0 is never answered: the window [0, 3 s] closes unanswered; "eventually quiet" is only
    // open on that trace (a later answer could come), so it fails nothing. The log runs to the end of the run:
    // the request, 25 readings and the retry.
    assert_eq!(
        (cx.failure.property.as_str(), cx.failure.time),
        ("answered within 3 s", Some(ms(0)))
    );
    assert_eq!(cx.log.entries.len(), 27);
    let replayed = ScheduleExplorer::replay(cx, &mut scenario).unwrap();
    assert_eq!(replayed.output.horizon, Some(secs(5)));
    let violation = replayed.output.violation.unwrap();
    assert_eq!(violation.witness.index, 0);
    assert_eq!(
        violation.state,
        Some(replayed.output.trace[0].state.clone())
    );
}

/// A hand-written run judged by the properties: the online violation first, else the offline formulas.
#[test]
fn judge_turns_a_hand_written_run_into_a_scenario_run() {
    let low = SimProperty::at_most("x ≤ 1", 1.0, |x: &f64| *x);
    let properties = ExplorationProperties {
        formulas: vec![("x stays low".to_owned(), F::always(F::atom(low)))],
        ..ExplorationProperties::default()
    };
    let trace: Vec<_> = [0.5, 2.0, 0.0]
        .iter()
        .enumerate()
        .map(|(k, x)| TraceSample::new(ms(k as u64), *x))
        .collect();
    let run = MonitoredRun {
        trace: trace.clone(),
        horizon: None,
        violation: None,
    };
    let judged = properties.judge(run).unwrap();
    let failure = judged.failure.expect("violated");
    assert_eq!(
        (failure.property.as_str(), failure.time),
        ("x stays low", Some(ms(1)))
    );
    assert_eq!(judged.output.violation.unwrap().state, Some(2.0));
    let passing = MonitoredRun {
        trace: trace[..1].to_vec(),
        ..MonitoredRun::default()
    };
    assert_eq!(properties.judge(passing).unwrap().failure, None);
}

/// Swift's `.devs` advances the clock and ignores the time it reached, so a capped or paused clock fires events early,
/// and an event due
/// before the clock stops the process. Rust leaves the event pending and ends the run at the time reached.
#[test]
fn a_capped_or_paused_clock_ends_the_run_at_the_time_reached() {
    let run_with = |clock: SimulationClock| {
        let mut scenario = DevsScenario::new(
            "clocked",
            ExplorationProperties::invariants(vec![kernel_fixtures::answered_within_3_s()]),
            move || {
                let mut built = request_ack_model(0.01);
                built.clock = Some(clock);
                Ok(built)
            },
        );
        scenario.run_once(&mut ExploringOracle::keyed(7, BTreeMap::new()))
    };
    // Natural outcomes (every packet delivered), capped at 1.05 s: the events to the timeout at 1 s run; the reading
    // at 1.1 s stays pending and the horizon is the cap.
    let capped = run_with(SimulationClock::with_max_duration(ms(1_050))).unwrap();
    assert_eq!((capped.horizon, capped.violation), (Some(ms(1_050)), None));
    let mut paused = SimulationClock::new();
    paused.pause();
    let held = run_with(paused).unwrap();
    assert_eq!(
        (held.horizon, held.violation),
        (Some(VirtualTime::ZERO), None)
    );
    let mut late = SimulationClock::new();
    late.advance_to(secs(1)).unwrap();
    let error = run_with(late).unwrap_err();
    assert!(
        matches!(
            error,
            KernelScenarioError::Clock(SimError::NonMonotonicTime { .. })
        ),
        "{error:?}"
    );
}

/// The same capped run, counted: the request, its arrival and answer, 5 readings and the timeout are observed; a
/// counting oracle sees 6 choices (the request and the readings; the lossless reply makes none).
#[test]
fn a_capped_run_observes_only_the_events_before_the_cap() {
    let properties = ExplorationProperties {
        formulas: vec![(
            "anything".to_owned(),
            F::eventually(F::atom(SimProperty::boolean(
                "pending",
                |s: &kernel_fixtures::ProtocolState| s.pending_since.is_some(),
            ))),
        )],
        ..ExplorationProperties::default()
    };
    let mut scenario = DevsScenario::new("capped", properties, || {
        let mut built = request_ack_model(0.01);
        built.clock = Some(SimulationClock::with_max_duration(ms(1_050)));
        Ok::<_, ChoiceError>(built)
    });
    let mut oracle = ExploringOracle::keyed(7, BTreeMap::new());
    let run = scenario.run_once(&mut oracle).unwrap();
    let times: Vec<u64> = run.trace.iter().map(|s| s.time.as_millis()).collect();
    assert_eq!(times, [0, 10, 20, 100, 300, 500, 700, 900, 1_000]);
    assert_eq!(run.trace.last().and_then(|s| s.choice_index), Some(6));
    // A plain generator is an oracle too (no counting): the same events, no choice indices.
    let mut plain = Xoshiro256StarStar::new(7);
    let again = scenario.run_once(&mut plain).unwrap();
    assert_eq!(again.trace.len(), 9);
    assert!(again.trace.iter().all(|s| s.choice_index.is_none()));
}

/// A handler that schedules in the past: without a clock the monitor reports the unsorted observations, never a
/// silent reorder.
#[test]
fn an_event_scheduled_in_the_past_is_an_error() {
    struct Backwards;
    impl sarita_sim::DevsModel for Backwards {
        type Payload = u8;
        type State = u8;
        type Error = ChoiceError;
        fn handle(
            &mut self,
            event: &sarita_sim::Scheduled<u8>,
            fel: &mut sarita_sim::FutureEventList<u8>,
            _oracle: &mut dyn sarita_sim::ChoiceOracle,
        ) -> Result<(), ChoiceError> {
            if event.payload == 0 {
                fel.schedule(ms(1), 0, 1);
            }
            Ok(())
        }
        fn project(&self) -> u8 {
            0
        }
    }
    let mut scenario = DevsScenario::new("backwards", ExplorationProperties::default(), || {
        let mut fel = sarita_sim::FutureEventList::new();
        fel.schedule(ms(5), 0, 0);
        Ok(sarita_sim::DevsExplorationModel::new(
            Backwards,
            fel,
            secs(1),
        ))
    });
    let error = scenario
        .run_once(&mut Xoshiro256StarStar::new(1))
        .unwrap_err();
    assert!(matches!(error, KernelScenarioError::Trace(_)), "{error:?}");
}
