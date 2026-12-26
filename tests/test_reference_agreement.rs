// Copyright (c) 2026 the Sarita project authors

//! Property-based gates (proptest, fixed seed, no failure persistence): the offline `TraceEvaluator`, the online
//! `TraceMonitor` and the independent reference evaluator (`legacy_ltl`, Swift's `LegacyLTLReference`) agree.
//!
//! The reference is two-valued with an end-of-trace convention, so "agree on the verdict kind" means: a satisfied
//! verdict is true to the reference (with the strong operators false at the end), one satisfied for every
//! extension also with them true; a violated verdict is false under both conventions; an inconclusive verdict of a
//! read-once formula is one whose reference answer depends on the end (the conventions differ, or an extension by
//! one or two samples, every proposition and `x` in {0, 0.6, −0.5}, changes it), as Swift's gate 1 requires. Witnesses: where Swift's tests assert them (`□p`
//! fails at the first failing sample, and the witness carries that sample's state), offline and online witnesses
//! are that sample, with its state.
//!
//! | Swift test (file)                                   | Rust test                                            |
//! | :-------------------------------------------------- | :--------------------------------------------------- |
//! | `agreesWithOldEngine` (PropertyBasedGateTests), over the full language | `offline_verdicts_agree_with_the_reference` |
//! | `always` (KnownVerdictTests), witness index and state, generalised | `offline_monitor_and_reference_agree_on_bounded_formulas` |
//! | `refusals` (TraceMonitorTests), generalised         | `the_monitor_refuses_exactly_the_unbounded_formulas` |

mod gate_formulas;
mod legacy_ltl;

use gate_formulas::{GateState, atom, depends_on_short_extension, is_read_once};
use legacy_ltl::evaluate;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::verification::{
    Scope, TemporalFormula as F, TraceEvaluator, TraceMonitor, TraceMonitorError, TraceSample,
    Verdict,
};
use sarita_sim::{SimObservation, SimObservationPoint, VirtualTime};

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(0x5245_4645_5245_4E43),
        failure_persistence: None,
        ..Config::default()
    }
}

fn window() -> impl Strategy<Value = VirtualTime> {
    prop::sample::select(vec![0_u64, 1_000, 2_000, 5_000])
        .prop_map(|us| VirtualTime::from_micros(us).unwrap_or(VirtualTime::ZERO))
}

/// Formulas of depth ≤ 4 over every operator of the language (and the `response` and `leads_to` shorthands).
fn formula() -> impl Strategy<Value = F<GateState>> {
    (0_usize..5)
        .prop_map(atom)
        .prop_recursive(4, 24, 2, |inner| {
            let pair = || (inner.clone(), inner.clone());
            prop_oneof![
                inner.clone().prop_map(F::negated),
                pair().prop_map(|(l, r)| F::and(l, r)),
                pair().prop_map(|(l, r)| F::or(l, r)),
                pair().prop_map(|(l, r)| F::implies(l, r)),
                inner.clone().prop_map(F::next),
                inner.clone().prop_map(F::weak_next),
                inner.clone().prop_map(F::always),
                inner.clone().prop_map(F::eventually),
                pair().prop_map(|(l, r)| F::until(l, r)),
                pair().prop_map(|(l, r)| F::weak_until(l, r)),
                (window(), inner.clone()).prop_map(|(d, f)| F::eventually_within(d, f)),
                (window(), inner.clone()).prop_map(|(d, f)| F::always_within(d, f)),
                (window(), pair()).prop_map(|(d, (t, r))| F::response(t, r, Some(d))),
                pair().prop_map(|(p, q)| F::leads_to(p, q)),
            ]
        })
}

/// Bounded formulas of depth ≤ 4, the ones a monitor accepts.
fn bounded_formula() -> impl Strategy<Value = F<GateState>> {
    (0_usize..5)
        .prop_map(atom)
        .prop_recursive(4, 24, 2, |inner| {
            prop_oneof![
                inner.clone().prop_map(F::negated),
                (inner.clone(), inner.clone()).prop_map(|(l, r)| F::and(l, r)),
                (inner.clone(), inner.clone()).prop_map(|(l, r)| F::or(l, r)),
                (inner.clone(), inner.clone()).prop_map(|(l, r)| F::implies(l, r)),
                inner.clone().prop_map(F::next),
                inner.clone().prop_map(F::weak_next),
                (window(), inner.clone()).prop_map(|(d, f)| F::eventually_within(d, f)),
                (window(), inner).prop_map(|(d, f)| F::always_within(d, f)),
            ]
        })
}

/// Propositional formulas (no temporal operator): `□f` fails exactly at the first sample where `f` is false.
fn propositional() -> impl Strategy<Value = F<GateState>> {
    (0_usize..5)
        .prop_map(atom)
        .prop_recursive(3, 12, 2, |inner| {
            prop_oneof![
                inner.clone().prop_map(F::negated),
                (inner.clone(), inner.clone()).prop_map(|(l, r)| F::and(l, r)),
                (inner.clone(), inner.clone()).prop_map(|(l, r)| F::or(l, r)),
                (inner.clone(), inner).prop_map(|(l, r)| F::implies(l, r)),
            ]
        })
}

/// Up to `max` samples 0–3 ms apart (equal times included); `x` in [−0.8, 0.8), never NaN (the reference reads a
/// NaN margin as "false", the evaluator as a violation; NaN agreement is `test_monitor_agreement`'s gate).
fn trace(max: usize) -> impl Strategy<Value = Vec<TraceSample<GateState>>> {
    prop::collection::vec((0_u64..4, 0_u8..8, -0.8_f64..0.8), 0..=max).prop_map(|steps| {
        let mut micros = 0;
        steps
            .into_iter()
            .enumerate()
            .map(|(k, (gap, bits, x))| {
                micros += if k > 0 { gap * 1_000 } else { 0 };
                let time = VirtualTime::from_micros(micros).unwrap_or(VirtualTime::ZERO);
                TraceSample::new(time, GateState { bits, x })
            })
            .collect()
    })
}

/// Values of `x` for extension samples: inside both real atoms, above `x ≤ 0.5`, below `x ≥ -0.3`.
const EXTENSION_X: [f64; 3] = [0.0, 0.6, -0.5];

fn observation(k: usize, sample: &TraceSample<GateState>) -> SimObservation {
    SimObservation::new(SimObservationPoint::Sample(k as u64), sample.time, Some(k))
}

fn kind(v: &Verdict) -> &'static str {
    match v {
        Verdict::Satisfied { .. } => "satisfied",
        Verdict::Violated(_) => "violated",
        Verdict::Inconclusive { .. } => "inconclusive",
    }
}

proptest! {
    #![proptest_config(config(1_500))]

    #[test]
    fn offline_verdicts_agree_with_the_reference(f in formula(), samples in trace(12)) {
        prop_assume!(!samples.is_empty());
        let verdict = TraceEvaluator::default().evaluate(&f, &samples).unwrap();
        let (ended_false, ended_true) = (evaluate(&f, 0, &samples, false), evaluate(&f, 0, &samples, true));
        match &verdict {
            Verdict::Satisfied { scope, .. } => {
                prop_assert!(ended_false, "satisfied, reference false: {}", f);
                if *scope == Scope::AnyExtension {
                    prop_assert!(ended_true, "satisfied for every extension, reference false at the end: {}", f);
                }
            }
            Verdict::Violated(_) => {
                prop_assert!(!ended_false && !ended_true, "violated, reference true: {}", f);
            }
            Verdict::Inconclusive { .. } => {
                if is_read_once(&f) {
                    let depends = ended_false != ended_true
                        || depends_on_short_extension(&f, &samples, ended_false, &EXTENSION_X);
                    prop_assert!(depends, "read-once, inconclusive, reference settled: {}", f);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(config(600))]

    /// After every sample, the monitor's status of a bounded `f` has the kind of the offline verdict of `□f` on the
    /// samples so far, and both agree with the reference on `□f`. The monitor keeps the state at its witness. Its
    /// witness is where the first violation *decided* shows, so it can differ from the offline one (the first in
    /// the trace) while an earlier index waits for its window to close (as in Swift); for a propositional `f` both
    /// are the first sample where the reference finds `f` false.
    #[test]
    fn offline_monitor_and_reference_agree_on_bounded_formulas(
        f in prop_oneof![bounded_formula(), propositional()],
        samples in trace(16),
    ) {
        let always = F::always(f.clone());
        let mut monitor = TraceMonitor::new(vec![], vec![], vec![("f".to_owned(), f.clone())], false).unwrap();
        for k in 1..=samples.len() {
            let sample = &samples[k - 1];
            monitor.observe(&observation(k - 1, sample), sample.state.clone()).unwrap();
            let seen = &samples[..k];
            let online = monitor.finish().unwrap().remove(0).verdict;
            let offline = TraceEvaluator::default().evaluate(&always, seen).unwrap();
            prop_assert_eq!(kind(&online), kind(&offline), "after {} samples: {}", k, f);
            let (ended_false, ended_true) = (evaluate(&always, 0, seen, false), evaluate(&always, 0, seen, true));
            match &offline {
                Verdict::Satisfied { .. } => prop_assert!(ended_false),
                Verdict::Violated(_) => prop_assert!(!ended_false && !ended_true),
                Verdict::Inconclusive { .. } => {}
            }
            let (Some(on), Some(off)) = (online.witness(), offline.witness()) else { continue };
            prop_assert_eq!(monitor.first_violation_state(), on.state_in(seen));
            if is_propositional(&f) {
                let first = (0..k).find(|&j| !evaluate(&f, j, seen, false));
                prop_assert_eq!((Some(on.index), Some(off.index)), (first, first), "{}", f);
                prop_assert_eq!(on.state_in(seen), Some(&seen[off.index].state));
            }
        }
    }

    #[test]
    fn the_monitor_refuses_exactly_the_unbounded_formulas(f in formula()) {
        let made = TraceMonitor::new(vec![], vec![], vec![("f".to_owned(), f.clone())], true);
        match made {
            Ok(_) => prop_assert!(f.is_bounded()),
            Err(error) => {
                prop_assert!(!f.is_bounded());
                prop_assert_eq!(error, TraceMonitorError::UnboundedFormula { name: "f".to_owned() });
            }
        }
    }
}

fn is_propositional(f: &F<GateState>) -> bool {
    match f {
        F::Atom(_) => true,
        F::Not(a) => is_propositional(a),
        F::And(a, b) | F::Or(a, b) | F::Implies(a, b) => is_propositional(a) && is_propositional(b),
        _ => false,
    }
}
