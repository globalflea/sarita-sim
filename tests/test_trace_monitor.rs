// Copyright (c) 2026 the Sarita project authors

//! The Swift reference's `TraceMonitorTests` and the parts of `OnlineStepPropertyTests` that need no hybrid run.
//! Swift times are `.seconds(k)`; here `VirtualTime::from_secs(k)` (the same instant, in ns).
//!
//! | Swift test (file)                                         | Rust test                                              |
//! | :-------------------------------------------------------- | :----------------------------------------------------- |
//! | `boundedResponse` (TraceMonitorTests)                     | `bounded_response_is_decided_when_its_window_closes`   |
//! | `refusals` (TraceMonitorTests)                            | `unbounded_formulas_are_refused_and_time_going_backwards_fails` |
//! | `keepsGoing` (TraceMonitorTests)                          | `without_stop_on_violation_every_property_keeps_its_first_witness` |
//! | `devsWrapper` (TraceMonitorTests), monitor part           | `invariant_witness_matches_the_devs_wrapper_case`, `witness_carries_the_oracle_choice_index` |
//! | `devsWrapper`, the `DEVSTraceMonitor` / FEL wrapper itself | `the_wrapper_stops_the_run_at_the_first_violation` (`test_devs_monitor_scrub.rs`) |
//! | `dissipationHolds` (OnlineStepPropertyTests)              | `energy_dissipation_holds_under_every_solver_damped_and_undamped` (`test_online_step_property.rs`) |
//! | `exactToleranceFalseAlarms` (OnlineStepPropertyTests)     | `exact_tolerance_raises_false_alarms_under_the_adaptive_solvers` (`test_online_step_property.rs`) |
//! | `energyGainStopsAndReplays` (OnlineStepPropertyTests)     | `an_energy_gain_stops_the_run_and_its_choice_prefix_replays_it` (`test_online_step_property.rs`); its step-property witness shape in `step_property_witness_names_the_step` |
//! | `stopsInsideHorizon` (OnlineStepPropertyTests)            | `an_invariant_violated_inside_a_horizon_stops_the_run_at_that_sample` (`test_online_step_property.rs`) |

use sarita_sim::verification::{
    MonitorStep, SimProperty, StepProperty, TemporalFormula as F, Tolerance, TraceError,
    TraceMonitor, TraceMonitorError, Verdict,
};
use sarita_sim::{
    ChoiceOracle, ChoicePoint, RecordingOracle, SimObservation, SimObservationPoint, VirtualTime,
};

fn secs(s: u64) -> VirtualTime {
    VirtualTime::from_secs(s).expect("in range")
}

fn observation(s: u64) -> SimObservation {
    SimObservation::new(SimObservationPoint::Discrete, secs(s), None)
}

fn label(name: &'static str) -> F<String> {
    F::atom(SimProperty::boolean(name, move |s: &String| s == name))
}

#[test]
fn bounded_response_is_decided_when_its_window_closes() {
    let formula = F::implies(label("req"), F::eventually_within(secs(2), label("resp")));
    let mut monitor =
        TraceMonitor::new(vec![], vec![], vec![("reply".to_owned(), formula)], true).unwrap();
    let labels = ["req", "a", "resp", "req", "a", "a"];
    let mut stops = Vec::new();
    for (k, l) in labels.iter().enumerate() {
        stops.push(
            monitor
                .observe(&observation(k as u64), (*l).to_owned())
                .unwrap(),
        );
    }
    // The request at t=3 s has its deadline at 5 s; t=5 s is still inside the window, so only a sample after
    // 5 s would close it: nothing is decided violated yet.
    assert_eq!(stops, [false; 6]);
    assert!(monitor.first_violation().is_none());
    match &monitor.finish().unwrap()[0].verdict {
        Verdict::Inconclusive { pending, .. } => assert!(pending.contains("deadline"), "{pending}"),
        other => panic!("expected inconclusive, got {other:?}"),
    }

    assert!(monitor.observe(&observation(6), "a".to_owned()).unwrap());
    let (_, witness) = monitor.first_violation().unwrap();
    assert_eq!(witness.index, 3);
    assert_eq!(witness.time, secs(3));
    assert!(monitor.finish().unwrap()[0].verdict.is_violated());
}

#[test]
fn unbounded_formulas_are_refused_and_time_going_backwards_fails() {
    let refused = TraceMonitor::new(
        vec![],
        vec![],
        vec![("live".to_owned(), F::eventually(label("resp")))],
        true,
    );
    assert_eq!(
        refused.err(),
        Some(TraceMonitorError::UnboundedFormula {
            name: "live".to_owned()
        })
    );
    let any = SimProperty::boolean("any", |_: &String| true);
    let mut monitor = TraceMonitor::new(vec![any], vec![], vec![], true).unwrap();
    monitor.observe(&observation(2), "a".to_owned()).unwrap();
    assert_eq!(
        monitor.observe(&observation(1), "a".to_owned()),
        Err(TraceError::UnsortedTrace {
            index: 1,
            time: secs(1),
            previous: secs(2)
        })
    );
    assert_eq!(monitor.observation_count(), 1);
}

#[test]
fn without_stop_on_violation_every_property_keeps_its_first_witness() {
    let invariants = vec![
        SimProperty::at_most("x ≤ 1", 1.0, |x: &f64| *x),
        SimProperty::at_least("x ≥ 0", 0.0, |x: &f64| *x),
    ];
    let mut monitor = TraceMonitor::new(invariants, vec![], vec![], false).unwrap();
    for (k, x) in [0.5, 2.0, -1.0, 3.0].into_iter().enumerate() {
        assert!(!monitor.observe(&observation(k as u64), x).unwrap());
    }
    let reports = monitor.finish().unwrap();
    let indices: Vec<_> = reports
        .iter()
        .map(|r| r.verdict.witness().map(|w| w.index))
        .collect();
    assert_eq!(indices, [Some(1), Some(2)]);
    assert_eq!(monitor.first_violation().map(|(p, _)| p), Some("x ≤ 1"));
    assert_eq!(reports[0].verdict.witness().map(|w| w.margin), Some(-1.0));
}

#[test]
fn invariant_witness_matches_the_devs_wrapper_case() {
    // Swift: five events at 1…5 s, the handler counts them, the invariant `count ≤ 3` stops at the fourth.
    let invariant = SimProperty::at_most("count ≤ 3", 3.0, |n: &u32| f64::from(*n));
    let mut monitor = TraceMonitor::new(vec![invariant], vec![], vec![], true).unwrap();
    let mut count = 0;
    for k in 1..=5 {
        count += 1;
        let point = SimObservationPoint::Event { sequence: k };
        if monitor
            .observe(&SimObservation::new(point, secs(k), None), count)
            .unwrap()
        {
            break;
        }
    }
    assert_eq!(count, 4);
    let (property, witness) = monitor.first_violation().unwrap();
    assert_eq!(property, "count ≤ 3");
    assert_eq!((witness.index, witness.time), (3, secs(4)));
    assert_eq!(
        witness.explanation,
        "invariant 'count ≤ 3' fails, margin -1.0 at observation 3 (t=00:00:04.000)"
    );
}

#[test]
fn witness_carries_the_oracle_choice_index() {
    let invariant = SimProperty::at_most("drops ≤ 0", 0.0, |n: &u32| f64::from(*n));
    let mut monitor = TraceMonitor::new(vec![invariant], vec![], vec![], true).unwrap();
    let mut oracle = RecordingOracle::seeded(7);
    let mut drops = 0;
    for k in 1..=40 {
        if oracle
            .choose_bernoulli(&ChoicePoint::custom("drop"), 0.5)
            .unwrap()
        {
            drops += 1;
        }
        let point = SimObservationPoint::Event { sequence: k };
        let seen = SimObservation::new(point, secs(k), oracle.choice_index());
        if monitor.observe(&seen, drops).unwrap() {
            break;
        }
    }
    let (_, witness) = monitor.first_violation().unwrap();
    assert_eq!(witness.choice_index, oracle.choice_index());
    let outcomes = oracle.log().outcomes();
    assert_eq!(outcomes.last(), Some(&1));
    assert!(outcomes[..outcomes.len() - 1].iter().all(|&o| o == 0));
}

#[test]
fn step_property_witness_names_the_step() {
    // A synthetic energy trace with a kick (E × 2.25) at t=3 s, as `energyGainStopsAndReplays` injects.
    let energy = StepProperty::<f64, MonitorStep>::non_increasing(
        "energy",
        Tolerance::absolute(1e-9, "exact synthetic energies"),
        |e: &f64| *e,
    )
    .with_unit("J");
    let mut monitor = TraceMonitor::new(vec![], vec![energy], vec![], true).unwrap();
    let energies = [25.0, 24.0, 23.0, 23.0 * 2.25, 50.0];
    let mut stopped_at = None;
    for (k, e) in energies.into_iter().enumerate() {
        if monitor
            .observe(
                &SimObservation::new(
                    SimObservationPoint::Sample(k as u64),
                    secs(k as u64),
                    Some(k),
                ),
                e,
            )
            .unwrap()
        {
            stopped_at = Some(k);
            break;
        }
    }
    assert_eq!(stopped_at, Some(3));
    let (property, witness) = monitor.first_violation().unwrap();
    assert_eq!(property, "energy");
    assert_eq!(
        (witness.index, witness.time, witness.choice_index),
        (3, secs(3), Some(3))
    );
    assert!(witness.margin < -20.0);
    assert!(witness.explanation.contains("step property 'energy' fails"));
    assert!(witness.explanation.contains(" J at observation 3"));
}

#[test]
fn step_properties_need_two_observations_and_invariants_one() {
    let energy = StepProperty::<f64, MonitorStep>::non_increasing("e", Tolerance::Exact, |e| *e);
    let positive = SimProperty::at_least("e ≥ 0", 0.0, |e: &f64| *e);
    let mut monitor = TraceMonitor::new(vec![positive], vec![energy], vec![], true).unwrap();
    let reports = monitor.finish().unwrap();
    assert!(reports.iter().all(|r| r.verdict.is_inconclusive()));
    monitor.observe(&observation(0), 2.0).unwrap();
    let reports = monitor.finish().unwrap();
    assert_eq!(
        reports[0].verdict,
        Verdict::Satisfied {
            margin: 2.0,
            scope: sarita_sim::verification::Scope::WithinTrace
        }
    );
    match &reports[1].verdict {
        Verdict::Inconclusive { pending, .. } => assert_eq!(pending, "fewer than two observations"),
        other => panic!("{other:?}"),
    }
    monitor.observe(&observation(1), 1.5).unwrap();
    assert!(matches!(
        monitor.finish().unwrap()[1].verdict,
        Verdict::Satisfied { margin, .. } if margin == 0.5
    ));
}
