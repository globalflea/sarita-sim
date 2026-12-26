// Copyright (c) 2026 the Sarita project authors

//! The Swift reference's `PropertyBasedGateTests`, with Swift's generator ported draw for draw
//! (`gate_formulas`) and the old engine as an independent reference evaluator (`legacy_ltl`), plus the old
//! engine's own known answers from `KnownVerdictTests`' comments.
//!
//! | Swift test (file)                                      | Rust test                                          |
//! | :----------------------------------------------------- | :------------------------------------------------- |
//! | `agreesWithOldEngine` (PropertyBasedGateTests)         | `gate_1_definite_verdicts_agree_with_the_old_engine` |
//! | `definiteVerdictsAreSound` (PropertyBasedGateTests)    | `gate_2_definite_verdicts_hold_on_every_extension` |
//! | (none: checks the reference itself)                    | `the_reference_gives_the_old_engine_answers`       |

mod gate_formulas;
mod legacy_ltl;

use gate_formulas::{
    GateState, RandomFormulas, is_read_once, micros, old_answer_depends_on_future,
};
use legacy_ltl::{evaluate, legacy_answer};
use sarita_sim::VirtualTime;
use sarita_sim::verification::{
    Scope, SimProperty, TemporalFormula as F, TraceEvaluator, TraceSample, Verdict,
};

/// Swift gate 1: 10 000 random formulas over the old engine's operators; every definite verdict agrees with the old
/// engine, and an inconclusive verdict whose old answer no extension changes is Kleene incompleteness, never a
/// read-once formula.
#[test]
fn gate_1_definite_verdicts_agree_with_the_old_engine() {
    let mut rf = RandomFormulas::new(0xB2_0001);
    let (mut conclusive, mut inconclusive, mut kleene, mut read_once_open) = (0, 0, 0, 0);
    let mut examples = Vec::new();
    for _ in 0..10_000 {
        let formula = rf.formula(4, true, false);
        let count = rf.int(31);
        let trace = rf.trace(count);
        let old = legacy_answer(&formula, &trace);
        match TraceEvaluator::default()
            .evaluate(&formula, &trace)
            .unwrap()
        {
            Verdict::Satisfied { .. } => {
                conclusive += 1;
                assert!(old, "satisfied, old engine false: {formula}, n={count}");
            }
            Verdict::Violated(_) => {
                conclusive += 1;
                assert!(!old, "violated, old engine true: {formula}, n={count}");
            }
            Verdict::Inconclusive { .. } => {
                inconclusive += 1;
                let read_once = is_read_once(&formula);
                read_once_open += usize::from(read_once);
                if !old_answer_depends_on_future(&formula, &trace, &mut rf) {
                    assert!(
                        !read_once,
                        "read-once, open, no extension changes it: {formula}, n={count}"
                    );
                    kleene += 1;
                    if examples.len() < 5 {
                        examples.push(format!("{formula} n={count}"));
                    }
                }
            }
        }
    }
    assert_eq!(conclusive + inconclusive, 10_000);
    assert!(
        read_once_open > 0 && kleene < inconclusive,
        "{kleene} of {inconclusive} inconclusive, e.g. {examples:?}"
    );
    // Swift's comment for this seed: "48 of 790 inconclusive verdicts".
    assert_eq!((kleene, inconclusive), (48, 790), "e.g. {examples:?}");
}

/// Swift gate 2: a definite verdict on a prefix (with or without a horizon past its last sample) holds on every
/// extension, and robustness intervals only narrow.
#[test]
fn gate_2_definite_verdicts_hold_on_every_extension() {
    let mut rf = RandomFormulas::new(0xB2_0002);
    let mut definite = 0;
    for _ in 0..10_000 {
        let formula = rf.formula(4, false, true);
        let count = rf.int(21);
        let prefix = rf.trace(count);
        let slack = if rf.int(2) == 0 {
            None
        } else {
            Some([0, 1_000, 4_000][rf.int(3)])
        };
        let last = prefix.last().map_or(VirtualTime::ZERO, |s| s.time);
        let horizon = slack.map(|us| last.saturating_add(micros(us)));
        let added = 1 + rf.int(10);
        let gap = slack.unwrap_or(0) + rf.int(3) as u64 * 1_000;
        let extended = rf.extend(&prefix, added, Some(gap));

        let before = TraceEvaluator::new(horizon)
            .evaluate(&formula, &prefix)
            .unwrap();
        let after = TraceEvaluator::default()
            .evaluate(&formula, &extended)
            .unwrap();
        match before {
            Verdict::Violated(_) => {
                definite += 1;
                assert!(
                    after.is_violated(),
                    "violated on the prefix, {after:?} after: {formula}"
                );
            }
            Verdict::Satisfied {
                scope: Scope::AnyExtension,
                ..
            } => {
                definite += 1;
                assert!(
                    matches!(
                        after,
                        Verdict::Satisfied {
                            scope: Scope::AnyExtension,
                            ..
                        }
                    ),
                    "definitely satisfied on the prefix, {after:?} after: {formula}"
                );
            }
            _ => {}
        }
        if prefix.is_empty() {
            continue;
        }
        let p = TraceEvaluator::new(horizon)
            .robustness(&formula, &prefix)
            .unwrap()[0];
        let e = TraceEvaluator::default()
            .robustness(&formula, &extended)
            .unwrap()[0];
        assert!(
            p.lower <= e.lower && e.upper <= p.upper,
            "{p:?} does not contain {e:?}: {formula}"
        );
        assert!(p.lower <= e.presumed && e.presumed <= p.upper);
    }
    assert!(definite > 1_000, "{definite} definite verdicts");
}

fn labelled(labels: &[&str]) -> Vec<TraceSample<String>> {
    labels
        .iter()
        .enumerate()
        .map(|(k, l)| TraceSample::new(micros(k as u64 * 1_000_000), (*l).to_owned()))
        .collect()
}

fn prop(name: &'static str) -> F<String> {
    F::atom(SimProperty::boolean(name, move |s: &String| {
        s.split(',').any(|part| part == name)
    }))
}

/// The old engine's conventions, as `KnownVerdictTests` recalls them
/// ("Old engine: violated whenever p holds on the last frame").
#[test]
fn the_reference_gives_the_old_engine_answers() {
    let (p, q) = (prop("p"), prop("q"));
    let at0 =
        |f: &F<String>, labels: &[&str], strong: bool| evaluate(f, 0, &labelled(labels), strong);
    // The end of the trace is false for strong operators, true with `strong_end_holds`.
    assert!(!at0(&F::next(p.clone()), &["p"], false));
    assert!(at0(&F::next(p.clone()), &["p"], true));
    assert!(at0(&F::weak_next(p.clone()), &["a"], false));
    assert!(!at0(&F::eventually(p.clone()), &["a", "b"], false));
    assert!(at0(&F::eventually(p.clone()), &["a", "b"], true));
    assert!(!at0(
        &F::always(F::implies(p.clone(), F::next(q.clone()))),
        &["a", "p"],
        false
    ));
    // Until: q must come, p before it; weak until: or p to the end.
    assert!(at0(
        &F::until(p.clone(), q.clone()),
        &["p", "p", "q"],
        false
    ));
    assert!(!at0(
        &F::until(p.clone(), q.clone()),
        &["p", "a", "q"],
        true
    ));
    assert!(!at0(&F::until(p.clone(), q.clone()), &["p", "p"], false));
    assert!(at0(&F::until(p.clone(), q.clone()), &["p", "p"], true));
    assert!(at0(
        &F::weak_until(p.clone(), q.clone()),
        &["p", "p"],
        false
    ));
    // Windows are closed intervals; an unclosed ◇[≤d] is false, an unclosed □[≤d] true.
    let five = VirtualTime::from_secs(5).unwrap();
    assert!(at0(&F::always_within(five, p.clone()), &["p", "p"], false));
    assert!(!at0(
        &F::eventually_within(five, q.clone()),
        &["p", "p"],
        false
    ));
    assert!(at0(
        &F::eventually_within(five, q.clone()),
        &["p", "p"],
        true
    ));
    let six: Vec<&str> = vec!["p", "a", "a", "a", "a", "q"];
    assert!(at0(&F::eventually_within(five, q.clone()), &six, false));
    // Past the end, everything is the convention; an empty trace was "vacuously true".
    assert!(evaluate(&p, 3, &labelled(&["p"]), true) && !evaluate(&p, 3, &labelled(&["p"]), false));
    assert!(legacy_answer(&F::always(p.clone()), &[]));
    // A NaN margin is "false" to the old engine (the production evaluator reports it as a violation instead).
    let nan = F::atom(SimProperty::new("bad", |_: &GateState| f64::NAN));
    let state = vec![TraceSample::new(
        VirtualTime::ZERO,
        GateState { bits: 0, x: 0.0 },
    )];
    assert!(!evaluate(&nan, 0, &state, false) && evaluate(&F::negated(nan), 0, &state, false));
}
