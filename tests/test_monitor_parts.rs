// Copyright (c) 2026 the Sarita project authors

//! The pieces added with the online monitor: `SlidingWindow`, `Tolerance`, `leads_to`, `custom_with_arity`, and the
//! Swift monitor defects the port fixes.
//!
//! | Swift test (file)                                   | Rust test                                       |
//! | :-------------------------------------------------- | :---------------------------------------------- |
//! | (none: Swift tests `SlidingExtreme` only through the evaluator) | `sliding_window_*`                   |
//! | (none: `Tolerance` is exercised by the hybrid runs) | `tolerance_epsilon_follows_the_solver_model`    |
//! | (none) `leadsTo`, `custom(_:arity:)`                | `leads_to_is_response_without_deadline`, `custom_with_arity_keeps_the_arity` |
//! | (none: Swift defects)                               | `nan_masked_by_or_is_a_violation_online_as_offline`, `long_runs_compact_the_buffer_without_changing_verdicts` |

use sarita_sim::verification::{
    MonitorStep, SimProperty, SimStep, SlidingWindow, SolverErrorModel, TemporalFormula as F,
    Tolerance, TraceEvaluator, TraceMonitor, TraceMonitorError, TraceSample,
};
use sarita_sim::{ChoiceKind, ChoicePoint, SimObservation, SimObservationPoint, VirtualTime};

fn millis(ms: u64) -> VirtualTime {
    VirtualTime::from_millis(ms).unwrap()
}

fn observation(k: usize, time: VirtualTime) -> SimObservation {
    SimObservation::new(SimObservationPoint::Sample(k as u64), time, None)
}

#[test]
fn sliding_window_keeps_the_extreme_of_the_candidates_left() {
    // Walked backwards as the evaluator does: push i, evict past the window's high end.
    let values = [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0];
    let width = 2;
    let mut max = SlidingWindow::maximum();
    let mut min = SlidingWindow::minimum();
    for i in (0..values.len()).rev() {
        max.push(i, values[i]);
        min.push(i, values[i]);
        max.evict_above(i + width);
        min.evict_above(i + width);
        let window = &values[i..(i + width + 1).min(values.len())];
        let expected_max = window.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let expected_min = window.iter().copied().fold(f64::INFINITY, f64::min);
        assert_eq!(max.extreme(), Some(expected_max), "max at {i}");
        assert_eq!(min.extreme(), Some(expected_min), "min at {i}");
    }
    assert!(max.keeps_maximum() && !min.keeps_maximum());
}

#[test]
fn sliding_window_drops_dominated_candidates_and_empties() {
    let mut max = SlidingWindow::maximum();
    assert!(max.is_empty());
    assert_eq!(max.extreme(), None);
    max.push(5, 1.0);
    max.push(4, 2.0);
    // 1.0 at 5 is dominated by 2.0 at 4; a tie also drops the older candidate.
    assert_eq!(max.candidate_count(), 1);
    max.push(3, 2.0);
    assert_eq!(max.candidate_count(), 1);
    max.push(2, 0.5);
    assert_eq!(max.candidate_count(), 2);
    max.evict_above(2);
    assert_eq!(max.extreme(), Some(0.5));
    max.evict_above(1);
    assert!(max.is_empty());
}

#[test]
fn tolerance_epsilon_follows_the_solver_model() {
    assert_eq!(Tolerance::Exact.epsilon(0.5), 0.0);
    assert_eq!(Tolerance::absolute(0.25, "test").epsilon(0.0), 0.25);
    let rk4 = Tolerance::FromSolver {
        solver: SolverErrorModel::FixedStepOrder4,
        scale: 100.0,
    };
    assert_eq!(rk4.epsilon(0.1), 100.0 * 0.1_f64.powf(4.0));
    assert_eq!(rk4.epsilon(0.0), 0.0);
    assert_eq!(rk4.epsilon(f64::NAN), 0.0);
    let dp5 = Tolerance::FromSolver {
        solver: SolverErrorModel::Adaptive {
            absolute_error: 1e-10,
            relative_error: 1e-4,
        },
        scale: 100.0,
    };
    assert_eq!(dp5.epsilon(0.01), 100.0 * (1e-10 + 1e-4));
    let step = MonitorStep::new(SimObservationPoint::Discrete, millis(1_000), millis(1_010));
    assert_eq!(step.seconds(), 0.01);
}

#[test]
fn leads_to_is_response_without_deadline() {
    let p = || F::atom(SimProperty::boolean("p", |s: &u8| *s == 1));
    let q = || F::atom(SimProperty::boolean("q", |s: &u8| *s == 2));
    let leads = F::leads_to(p(), q());
    assert_eq!(leads.to_string(), F::response(p(), q(), None).to_string());
    assert_eq!(leads.to_string(), "□((p → ◇(q)))");
    assert!(!leads.is_bounded());
}

#[test]
fn custom_with_arity_keeps_the_arity() {
    let point = ChoicePoint::custom_with_arity("route", 3);
    assert_eq!(point, ChoicePoint::new(ChoiceKind::Custom, "route", 3));
    assert_eq!(
        ChoicePoint::custom("x"),
        ChoicePoint::custom_with_arity("x", 2)
    );
    assert!(point.validate(2, None).is_ok());
    assert!(
        ChoicePoint::custom_with_arity("one", 1)
            .validate(0, None)
            .is_err()
    );
}

#[test]
fn restore_refuses_a_state_of_another_monitor() {
    let one = TraceMonitor::<u8>::new(vec![], vec![], vec![], true).unwrap();
    let invariant = SimProperty::boolean("any", |_: &u8| true);
    let mut two = TraceMonitor::new(vec![invariant], vec![], vec![], true).unwrap();
    assert_eq!(
        two.restore(one.save()),
        Err(TraceMonitorError::StateMismatch)
    );
}

/// Swift's monitor feeds a NaN margin to "or" as −∞, so `x ≤ 0.5 ∨ p` with `p` true settles the index
/// as satisfied and the NaN is never reported, while the offline evaluator reports it. Rust reports it online too.
#[test]
fn nan_masked_by_or_is_a_violation_online_as_offline() {
    let formula = F::or(
        F::atom(SimProperty::at_most("x ≤ 0.5", 0.5, |s: &(f64, bool)| {
            s.0
        })),
        F::atom(SimProperty::boolean("p", |s: &(f64, bool)| s.1)),
    );
    let states = [(0.1, false), (f64::NAN, true), (0.2, false)];
    let trace: Vec<_> = states
        .iter()
        .enumerate()
        .map(|(k, s)| TraceSample::new(millis(k as u64), *s))
        .collect();
    let offline = TraceEvaluator::default()
        .evaluate(&F::always(formula.clone()), &trace)
        .unwrap();
    assert_eq!(offline.witness().map(|w| w.index), Some(1));

    let mut monitor =
        TraceMonitor::new(vec![], vec![], vec![("f".to_owned(), formula)], true).unwrap();
    let stops: Vec<bool> = trace
        .iter()
        .enumerate()
        .map(|(k, s)| monitor.observe(&observation(k, s.time), s.state).unwrap())
        .collect();
    // Swift: [false, false, false] and a satisfied verdict.
    assert_eq!(stops, [false, true, false]);
    let verdict = monitor.finish().unwrap().remove(0).verdict;
    let witness = verdict.witness().unwrap();
    assert_eq!((witness.index, witness.time), (1, millis(1)));
    assert!(witness.margin.is_nan());
    assert!(
        witness
            .explanation
            .contains("property 'x ≤ 0.5' is NaN at observation 1")
    );
}

/// Swift's `finish` returns the offline verdict of the undecided part as is, so a witness found there
/// carries an index into that part, not into the run. In Swift only a NaN the settling pass missed reaches that path,
/// and Rust settles it while observing; the witness index is global either way.
#[test]
fn a_violation_after_settled_indices_has_a_global_index() {
    let formula = F::eventually_within(
        millis(10),
        F::atom(SimProperty::at_most("x ≤ 1", 1.0, |x: &f64| *x)),
    );
    let mut monitor =
        TraceMonitor::new(vec![], vec![], vec![("f".to_owned(), formula)], false).unwrap();
    let xs = [0.0, 0.0, 0.0, 0.0, 0.0, f64::NAN];
    for (k, x) in xs.into_iter().enumerate() {
        monitor
            .observe(&observation(k, millis(k as u64 * 20)), x)
            .unwrap();
    }
    let verdict = monitor.finish().unwrap().remove(0).verdict;
    assert_eq!(verdict.witness().map(|w| w.index), Some(5));
}

#[test]
fn long_runs_compact_the_buffer_without_changing_verdicts() {
    let formula =
        F::eventually_within(millis(3), F::atom(SimProperty::boolean("p", |b: &bool| *b)));
    let trace: Vec<_> = (0..3_000_u64)
        .map(|k| TraceSample::new(millis(k), k % 3 == 0 || k == 2_999))
        .collect();
    let mut monitor = TraceMonitor::new(
        vec![],
        vec![],
        vec![("f".to_owned(), formula.clone())],
        true,
    )
    .unwrap();
    for (k, s) in trace.iter().enumerate() {
        assert!(!monitor.observe(&observation(k, s.time), s.state).unwrap());
    }
    let online = monitor.finish().unwrap().remove(0).verdict;
    let offline = TraceEvaluator::default()
        .evaluate(&F::always(formula), &trace)
        .unwrap();
    assert!(online.is_satisfied() && offline.is_satisfied());
    assert_eq!(format!("{online:?}"), format!("{offline:?}"));
    assert!(monitor.state().observation_count() == 3_000);
}
