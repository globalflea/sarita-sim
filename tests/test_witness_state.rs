// Copyright (c) 2026 the Sarita project authors

//! The state at a witness (Swift's `Witness.state`): `Witness::state_in` for
//! offline verdicts, `TraceMonitor::first_violation_state` online, `ScenarioViolation::state` in exploration.
//!
//! | Swift test (file)                                   | Rust test                                            |
//! | :-------------------------------------------------- | :--------------------------------------------------- |
//! | `always` (KnownVerdictTests), `witness?.state == "a"` | `an_offline_witness_has_the_state_of_its_sample`   |
//! | `energyGainStopsAndReplays` (OnlineStepPropertyTests), `again.state == witness.state` | hybrid: `an_energy_gain_stops_the_run_and_its_choice_prefix_replays_it` (`test_online_step_property.rs`); the DEVS form in `test_kernel_protocol.rs` (`violation.state`) and `a_monitor_keeps_the_state_at_its_first_witness` here |

use sarita_sim::verification::{
    MonitorStep, SimProperty, StepProperty, TemporalFormula as F, Tolerance, TraceEvaluator,
    TraceMonitor, TraceSample,
};
use sarita_sim::{SimObservation, SimObservationPoint, VirtualTime};

fn secs(s: u64) -> VirtualTime {
    VirtualTime::from_secs(s).unwrap()
}

fn prop(name: &'static str) -> F<String> {
    F::atom(SimProperty::boolean(name, move |s: &String| {
        s.split(',').any(|part| part == name)
    }))
}

fn labelled(labels: &[&str]) -> Vec<TraceSample<String>> {
    labels
        .iter()
        .enumerate()
        .map(|(k, l)| TraceSample::new(secs(k as u64), (*l).to_owned()))
        .collect()
}

#[test]
fn an_offline_witness_has_the_state_of_its_sample() {
    let trace = labelled(&["p", "p", "a", "p"]);
    let verdict = TraceEvaluator::default()
        .evaluate(&F::always(prop("p")), &trace)
        .unwrap();
    let witness = verdict.witness().unwrap();
    assert_eq!((witness.index, witness.time), (2, secs(2)));
    assert_eq!(witness.state_in(&trace), Some(&"a".to_owned()));
    // Another, shorter trace has no sample there.
    assert_eq!(witness.state_in(&trace[..2]), None);
    // `p U q` fails where `p` fails before `q` holds.
    let trace = labelled(&["p", "x", "q"]);
    let until = TraceEvaluator::default()
        .evaluate(&F::until(prop("p"), prop("q")), &trace)
        .unwrap();
    assert_eq!(
        until.witness().unwrap().state_in(&trace),
        Some(&"x".to_owned())
    );
}

fn observe(monitor: &mut TraceMonitor<f64>, k: u64, x: f64) -> bool {
    let observation =
        SimObservation::new(SimObservationPoint::Sample(k), secs(k), Some(k as usize));
    monitor.observe(&observation, x).unwrap()
}

#[test]
fn a_monitor_keeps_the_state_at_its_first_witness() {
    // Invariant: the state observed when it failed.
    let low = SimProperty::at_most("x ≤ 1", 1.0, |x: &f64| *x);
    let mut monitor = TraceMonitor::new(vec![low], vec![], vec![], true).unwrap();
    assert!(!observe(&mut monitor, 0, 0.5));
    assert_eq!(monitor.first_violation_state(), None);
    assert!(observe(&mut monitor, 1, 3.0));
    assert!(!observe(&mut monitor, 2, 5.0));
    assert_eq!(monitor.first_violation_state(), Some(&3.0));

    // Step property: the state after the step.
    let slow = StepProperty::<f64, MonitorStep>::new(
        "rises by ≤ 1",
        Tolerance::absolute(0.0, "test"),
        |a, _, b| 1.0 - (b - a),
    );
    let mut monitor = TraceMonitor::new(vec![], vec![slow], vec![], false).unwrap();
    for (k, x) in [0.0, 0.5, 2.5, 9.0].into_iter().enumerate() {
        observe(&mut monitor, k as u64, x);
    }
    assert_eq!(monitor.first_violation().map(|(_, w)| w.index), Some(2));
    assert_eq!(monitor.first_violation_state(), Some(&2.5));
}

#[test]
fn a_bounded_formula_witness_keeps_an_earlier_state_through_compaction_and_rewind() {
    // `x ≥ 0.5` must recur within 2 s: decided at observation 1 103, when the window of observation 1 100 closes;
    // the 1 100 settled samples before it are more than the monitor keeps (it compacts after 1 024).
    let positive = F::atom(SimProperty::at_least("x ≥ 0.5", 0.5, |x: &f64| *x));
    let recurs = F::eventually_within(secs(2), positive);
    let mut monitor =
        TraceMonitor::new(vec![], vec![], vec![("recurs".to_owned(), recurs)], false).unwrap();
    let signal = |k: u64| {
        if (1_100..1_104).contains(&k) {
            -(k as f64)
        } else {
            1.0
        }
    };
    for k in 0..1_100 {
        observe(&mut monitor, k, signal(k));
    }
    let saved = monitor.save();
    for k in 1_100..1_120 {
        observe(&mut monitor, k, signal(k));
    }
    let (_, witness) = monitor.first_violation().unwrap();
    assert_eq!(witness.index, 1_100);
    assert_eq!(monitor.first_violation_state(), Some(&-1_100.0));
    // Rewinding before the violation forgets it; running on finds it again with the same state.
    monitor.restore(saved).unwrap();
    assert_eq!(monitor.first_violation_state(), None);
    for k in 1_100..1_120 {
        observe(&mut monitor, k, signal(k));
    }
    assert_eq!(monitor.first_violation_state(), Some(&-1_100.0));
}
