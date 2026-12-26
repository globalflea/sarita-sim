// Copyright (c) 2026 the Sarita project authors

//! Known verdicts on made-up labelled traces (the same cases as the Swift reference's `KnownVerdictTests`).
//! Each sample is the set of propositions holding there, one per second unless times are given.

use sarita_sim::VirtualTime;
use sarita_sim::verification::{
    Scope, SimProperty, TemporalFormula as F, TraceError, TraceEvaluator, TraceSample, Verdict,
};

fn micros(us: u64) -> VirtualTime {
    VirtualTime::from_micros(us).expect("in range")
}

fn trace(labels: &[&str]) -> Vec<TraceSample<String>> {
    let times: Vec<u64> = (0..labels.len() as u64).map(|k| k * 1_000_000).collect();
    timed(labels, &times)
}

fn timed(labels: &[&str], micros_at: &[u64]) -> Vec<TraceSample<String>> {
    labels
        .iter()
        .zip(micros_at)
        .map(|(label, t)| TraceSample::new(micros(*t), (*label).to_owned()))
        .collect()
}

fn prop(name: &'static str) -> F<String> {
    F::atom(SimProperty::boolean(name, move |state: &String| {
        state.split(',').any(|part| part == name)
    }))
}

fn verdict(formula: &F<String>, trace: &[TraceSample<String>]) -> Verdict {
    TraceEvaluator::default()
        .evaluate(formula, trace)
        .expect("sorted trace")
}

fn satisfied(v: &Verdict, expected: Scope) -> bool {
    matches!(v, Verdict::Satisfied { scope, .. } if *scope == expected)
}

fn pending(v: &Verdict) -> &str {
    match v {
        Verdict::Inconclusive { pending, .. } => pending,
        other => panic!("expected an inconclusive verdict, got {other:?}"),
    }
}

fn witness_index(v: &Verdict) -> Option<usize> {
    v.witness().map(|w| w.index)
}

#[test]
fn eventually_is_inconclusive_without_p_and_satisfied_for_every_extension_once_p_occurs() {
    let open = verdict(&F::eventually(prop("p")), &trace(&["a", "b"]));
    assert!(pending(&open).contains("'p' not observed"));
    assert!(satisfied(
        &verdict(&F::eventually(prop("p")), &trace(&["a", "p"])),
        Scope::AnyExtension
    ));
}

#[test]
fn always_is_violated_at_the_first_failing_sample_and_otherwise_satisfied_within_the_trace_only() {
    let v = verdict(&F::always(prop("p")), &trace(&["p", "p", "a", "p"]));
    let witness = v.witness().expect("violated");
    assert_eq!((witness.index, witness.time), (2, micros(2_000_000)));
    assert_eq!(
        witness.explanation,
        "'p' fails at sample 2 (t=00:00:02.000)"
    );
    assert!(satisfied(
        &verdict(&F::always(prop("p")), &trace(&["p", "p"])),
        Scope::WithinTrace
    ));
}

#[test]
fn until_and_weak_until() {
    let until = || F::until(prop("p"), prop("q"));
    let weak = || F::weak_until(prop("p"), prop("q"));
    assert!(satisfied(
        &verdict(&until(), &trace(&["p", "p", "q"])),
        Scope::AnyExtension
    ));
    assert_eq!(
        witness_index(&verdict(&until(), &trace(&["p", "a", "q"]))),
        Some(1)
    );
    assert!(verdict(&until(), &trace(&["p", "p"])).is_inconclusive());
    assert!(satisfied(
        &verdict(&weak(), &trace(&["p", "p"])),
        Scope::WithinTrace
    ));
    assert_eq!(
        witness_index(&verdict(&weak(), &trace(&["p", "a"]))),
        Some(1)
    );
    assert!(satisfied(
        &verdict(&weak(), &trace(&["p", "q"])),
        Scope::AnyExtension
    ));
}

#[test]
fn next_and_weak_next_at_the_last_sample() {
    assert!(pending(&verdict(&F::next(prop("p")), &trace(&["p"]))).contains("no sample after"));
    assert!(satisfied(
        &verdict(&F::weak_next(prop("p")), &trace(&["a"])),
        Scope::WithinTrace
    ));
    assert!(satisfied(
        &verdict(&F::next(prop("p")), &trace(&["a", "p"])),
        Scope::AnyExtension
    ));
    assert_eq!(
        witness_index(&verdict(&F::next(prop("p")), &trace(&["a", "a"]))),
        Some(1)
    );
    let p_then_q = || F::always(F::implies(prop("p"), F::next(prop("q"))));
    assert!(verdict(&p_then_q(), &trace(&["a", "p"])).is_inconclusive());
    assert_eq!(
        witness_index(&verdict(&p_then_q(), &trace(&["p", "a", "q"]))),
        Some(1)
    );
}

#[test]
fn an_empty_trace_is_inconclusive_whatever_the_formula() {
    for formula in [
        F::always(prop("p")),
        F::eventually(prop("p")),
        F::negated(prop("p")),
        F::weak_next(prop("p")),
    ] {
        assert!(
            pending(&verdict(&formula, &[])).contains("empty trace"),
            "{formula}"
        );
    }
}

#[test]
fn a_response_whose_deadline_lies_past_the_end_is_inconclusive_and_violated_once_observed() {
    let formula = F::response(prop("req"), prop("resp"), Some(micros(5_000_000)));
    let labels = ["a", "req", "resp", "req", "a"];
    let times = [0, 1_000_000, 2_000_000, 9_200_000, 10_000_000];
    let open = verdict(&formula, &timed(&labels, &times));
    assert!(
        pending(&open).contains("deadline 00:00:05.000 after t=00:00:09.200"),
        "{open:?}"
    );

    // The deadline (14.2 s) is observed: by a later sample, or by a horizon past it.
    let mut longer = timed(&labels, &times);
    longer.push(TraceSample::new(micros(15_000_000), "a".to_owned()));
    let late = verdict(&formula, &longer);
    assert_eq!(witness_index(&late), Some(3));
    assert_eq!(
        late.witness().map(|w| w.explanation.as_str()),
        Some("no sample in [00:00:09.200, 00:00:14.200] satisfies 'resp'")
    );
    let with_horizon =
        |us: u64| TraceEvaluator::new(Some(micros(us))).evaluate(&formula, &timed(&labels, &times));
    assert_eq!(
        witness_index(&with_horizon(15_000_000).expect("sorted")),
        Some(3)
    );
    assert!(with_horizon(14_200_000).expect("sorted").is_inconclusive());

    let mut answered = timed(&labels, &times);
    answered.push(TraceSample::new(micros(14_200_000), "resp".to_owned()));
    assert!(satisfied(&verdict(&formula, &answered), Scope::WithinTrace));
}

#[test]
fn bounded_safety_partly_past_the_end() {
    let formula = F::always_within(micros(5_000_000), prop("p"));
    assert!(satisfied(
        &verdict(&formula, &trace(&["p", "p"])),
        Scope::WithinTrace
    ));
    assert_eq!(
        witness_index(&verdict(&formula, &trace(&["p", "a"]))),
        Some(1)
    );
    let closed = timed(&["p", "p", "a"], &[0, 5_000_000, 5_000_001]);
    assert!(satisfied(&verdict(&formula, &closed), Scope::AnyExtension));
}

#[test]
fn a_margin_that_is_not_a_number_and_an_unsorted_trace_are_reported_never_guessed() {
    let nan = F::negated(F::atom(SimProperty::new("bad", |_: &String| f64::NAN)));
    let v = verdict(&nan, &trace(&["a", "b"]));
    let witness = v.witness().expect("violated");
    assert_eq!(witness.index, 0);
    assert!(witness.explanation.contains("NaN") && witness.margin.is_nan());

    let unsorted = timed(&["p", "p"], &[1_000_000, 0]);
    assert_eq!(
        TraceEvaluator::default().evaluate(&F::always(prop("p")), &unsorted),
        Err(TraceError::UnsortedTrace {
            index: 1,
            time: VirtualTime::ZERO,
            previous: micros(1_000_000)
        })
    );
}

#[test]
fn measured_margins_come_through_and_formulas_print_readably() {
    let speed = |limit: f64| {
        F::atom(SimProperty::at_most("speed <= limit", limit, |s: &f64| *s).with_unit("m/s"))
    };
    let samples: Vec<TraceSample<f64>> = [3.0, 9.5, 4.0]
        .iter()
        .enumerate()
        .map(|(k, v)| TraceSample::new(micros(k as u64 * 1_000), *v))
        .collect();
    let evaluator = TraceEvaluator::default();
    let ok = evaluator
        .evaluate(&F::always(speed(10.0)), &samples)
        .expect("sorted");
    assert!(
        matches!(ok, Verdict::Satisfied { margin, scope: Scope::WithinTrace } if (margin - 0.5).abs() < 1e-12)
    );
    let bad = evaluator
        .evaluate(&F::always(speed(9.0)), &samples)
        .expect("sorted");
    let witness = bad.witness().expect("violated");
    assert_eq!(
        witness.explanation,
        "'speed <= limit' fails at sample 1 (t=00:00:00.001, margin -0.5 m/s)"
    );
    assert!((witness.margin + 0.5).abs() < 1e-12);

    let formula = F::response(prop("req"), prop("resp"), Some(micros(1_500_000)));
    assert_eq!(formula.to_string(), "□((req → ◇[≤ 00:00:01.500](resp)))");
    assert!(!formula.is_bounded() && F::next(prop("p")).is_bounded());
}
