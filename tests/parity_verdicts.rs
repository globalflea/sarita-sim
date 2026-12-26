// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: `TraceEvaluator` verdicts and robustness (fixture
//! `verdicts.json`): every evaluation of `KnownVerdictTests` and `AnalyticRobustnessTests`. The Rust
//! formula is built from the case's JSON formula form, the trace from its samples (labels, or `t` and `x` as
//! recorded, so no `sin`/`exp` is recomputed). Compared exactly: the formula's text, the verdict kind, margins (bit
//! patterns), scope, witness index, time, explanation and choice index, the pending text, and the robustness
//! interval `[lower, presumed, upper]` at every sample. `analytic_robustness_meets_the_closed_forms` re-asserts
//! `AnalyticRobustnessTests`' closed-form anchors (sine margin 0.1, witness 15, settling margin 0.02 − e^{−ζωT}).
//!
//! | Field | Rule | Reason |
//! | :--- | :--- | :--- |
//! | `error` text | the structured parts (`index`, `time`, `previous`) are compared; the wording is not | Swift prints the enum case (`unsortedTrace(index: 1, time: 00:00:00.000, previous: 00:00:01.000)`); Rust's `TraceError` has its own message. |

mod parity;

use parity::{Diff, array_at, f64_at, f64_of, field, opt_time_of, str_of, time_at, us_of};
use sarita_sim::verification::{
    Scope, SimProperty, TemporalFormula as F, TraceError, TraceEvaluator, TraceSample, Verdict,
};
use serde_json::Value;

const FAMILY: &str = "verdicts";

/// The exporter's one state type: a labelled sample or a sampled signal.
#[derive(Debug, Clone, Default)]
struct Sample {
    label: Option<String>,
    x: f64,
}

fn atom(v: &Value) -> F<Sample> {
    let name = str_of(v, "name").to_owned();
    let property = match str_of(v, "kind") {
        "label" => {
            let wanted = name.clone();
            SimProperty::boolean(name, move |s: &Sample| {
                s.label
                    .as_deref()
                    .is_some_and(|l| l.split(',').any(|p| p == wanted))
            })
        }
        "nan" => SimProperty::new(name, |_: &Sample| f64::NAN),
        "at_most" => SimProperty::at_most(name, f64_at(v, "limit"), |s: &Sample| s.x),
        "within" => SimProperty::within(
            name,
            f64_at(v, "lower"),
            f64_at(v, "upper"),
            |s: &Sample| s.x,
        ),
        other => panic!("unknown atom kind {other:?}"),
    };
    F::atom(property)
}

/// The Rust formula for the fixture's JSON formula form (described in the file's header).
fn formula(v: &Value) -> F<Sample> {
    let f = || formula(field(v, "f"));
    let (l, r) = (|| formula(field(v, "l")), || formula(field(v, "r")));
    match str_of(v, "op") {
        "atom" => atom(field(v, "atom")),
        "not" => F::negated(f()),
        "next" => F::next(f()),
        "weak_next" => F::weak_next(f()),
        "always" => F::always(f()),
        "eventually" => F::eventually(f()),
        "and" => F::and(l(), r()),
        "or" => F::or(l(), r()),
        "implies" => F::implies(l(), r()),
        "until" => F::until(l(), r()),
        "weak_until" => F::weak_until(l(), r()),
        "always_within" => F::always_within(time_at(v, "d_us"), f()),
        "eventually_within" => F::eventually_within(time_at(v, "d_us"), f()),
        other => panic!("unknown op {other:?}"),
    }
}

fn trace(v: &Value) -> Vec<TraceSample<Sample>> {
    array_at(v, "trace")
        .iter()
        .map(|s| {
            let state = match s.get("label") {
                Some(label) => Sample {
                    label: label.as_str().map(str::to_owned),
                    ..Sample::default()
                },
                // `t` is recorded for reference only: the atoms read `x`.
                None => Sample {
                    label: None,
                    x: f64_at(s, "x"),
                },
            };
            TraceSample::new(time_at(s, "t_us"), state)
        })
        .collect()
}

fn compare_verdict(d: &mut Diff, swift: &Value, rust: &Verdict) {
    let kind = str_of(swift, "kind");
    match (kind, rust) {
        ("satisfied", Verdict::Satisfied { margin, scope }) => {
            d.bits("satisfied margin", field(swift, "margin"), *margin);
            let scope = match scope {
                Scope::AnyExtension => "any_extension",
                Scope::WithinTrace => "within_trace",
            };
            d.eq("scope", str_of(swift, "scope"), scope);
        }
        ("violated", Verdict::Violated(w)) => {
            let sw = field(swift, "witness");
            d.eq("witness index", parity::int_at(sw, "index"), w.index as i64);
            d.eq(
                "witness time",
                Some(parity::int_at(sw, "t_us")),
                us_of(w.time),
            );
            d.eq(
                "witness explanation",
                str_of(sw, "explanation"),
                w.explanation.as_str(),
            );
            d.bits("witness margin", field(sw, "margin"), w.margin);
            let choice = field(sw, "choice_index").as_u64().map(|c| c as usize);
            d.eq("witness choice_index", choice, w.choice_index);
        }
        (
            "inconclusive",
            Verdict::Inconclusive {
                lower,
                upper,
                pending,
            },
        ) => {
            d.bits("inconclusive lower", field(swift, "margin_lower"), *lower);
            d.bits("inconclusive upper", field(swift, "margin_upper"), *upper);
            d.eq("pending", str_of(swift, "pending"), pending.as_str());
        }
        _ => d.fail(format!("verdict kind: swift {kind}, rust {rust:?}")),
    }
}

/// Swift's `unsortedTrace(index: I, time: HH:MM:SS.mmm, previous: HH:MM:SS.mmm)` as its parts.
fn swift_unsorted(text: &str) -> Option<(usize, String, String)> {
    let inner = text.strip_prefix("unsortedTrace(")?.strip_suffix(')')?;
    let mut parts = inner.split(", ");
    let index = parts.next()?.strip_prefix("index: ")?.parse().ok()?;
    let time = parts.next()?.strip_prefix("time: ")?.to_owned();
    let previous = parts.next()?.strip_prefix("previous: ")?.to_owned();
    Some((index, time, previous))
}

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let f = formula(field(case, "formula"));
    d.eq(
        "formula_text",
        str_of(case, "formula_text"),
        f.to_string().as_str(),
    );
    let samples = trace(case);
    let evaluator = TraceEvaluator::new(opt_time_of(field(case, "horizon_us")));
    let verdict = evaluator.evaluate(&f, &samples);
    let robustness = evaluator.robustness(&f, &samples);

    if let Some(error) = case.get("error") {
        let expected = error.as_str().and_then(swift_unsorted);
        for result in [verdict.err(), robustness.err()] {
            let got = result.map(
                |TraceError::UnsortedTrace {
                     index,
                     time,
                     previous,
                 }| { (index, time.clock_string(), previous.clock_string()) },
            );
            d.eq("error (structured)", expected.clone(), got);
        }
        return d.done();
    }
    match verdict {
        Ok(v) => compare_verdict(&mut d, field(case, "verdict"), &v),
        Err(e) => d.fail(format!("evaluate: {e}")),
    }
    match robustness {
        Ok(rs) => {
            let swift = array_at(case, "robustness");
            d.eq("robustness length", swift.len(), rs.len());
            for (i, (s, r)) in swift.iter().zip(&rs).enumerate() {
                d.bits(format!("robustness[{i}].lower"), &s[0], r.lower);
                d.bits(format!("robustness[{i}].presumed"), &s[1], r.presumed);
                d.bits(format!("robustness[{i}].upper"), &s[2], r.upper);
            }
        }
        Err(e) => d.fail(format!("robustness: {e}")),
    }
    d.done()
}

#[test]
fn verdicts_match_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 34);
    parity::compare_all(FAMILY, &fixture, compare);
    let errors = fixture
        .cases
        .iter()
        .filter(|c| c.get("error").is_some())
        .count();
    assert_eq!(errors, 1);
}

#[test]
fn verdicts_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    let sine = fixture
        .cases
        .iter()
        .position(|c| c["formula_text"] == "□(x ≤ 0.9)")
        .expect("sine case");
    let mut case = fixture.cases[sine].clone();
    let x = f64_of(&case["trace"][15]["x"]);
    case["trace"][15]["x"] = Value::String(parity::hex(x - 0.5));
    let found = compare(&case);
    assert!(
        found.iter().any(|m| m.starts_with("witness index")),
        "{found:?}"
    );

    let mut case = fixture.cases[0].clone();
    case["verdict"]["pending"] = Value::String("something else".to_owned());
    let found = compare(&case);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("pending"));
}

/// Swift `AnalyticRobustnessTests`' closed-form anchors, next to the fixture equality above: the Rust evaluator on
/// the recorded traces gives the analytic margins (to 1e-12), independently of Swift's recorded verdicts.
#[test]
fn analytic_robustness_meets_the_closed_forms() {
    let fixture = parity::load(FAMILY);
    let case = |text: &str| {
        let c = fixture.cases.iter().find(|c| {
            c["formula_text"]
                .as_str()
                .is_some_and(|f| f.starts_with(text))
        });
        c.unwrap_or_else(|| panic!("case {text}"))
    };
    let run = |c: &Value| {
        let (f, samples) = (formula(field(c, "formula")), trace(c));
        let evaluator = TraceEvaluator::new(None);
        let robustness = evaluator.robustness(&f, &samples).expect("robustness")[0];
        (
            evaluator.evaluate(&f, &samples).expect("verdict"),
            robustness,
        )
    };
    // sineMargin: □(x ≤ 1.1) on sin t through its peaks has margin 1.1 − 1; □(x ≤ 0.9) fails first at k = 15 with
    // the formula's robustness 0.9 − 1.
    match run(case("□(x ≤ 1.1)")).0 {
        Verdict::Satisfied {
            margin,
            scope: Scope::WithinTrace,
        } => assert!((margin - 0.1).abs() <= 1e-12),
        other => panic!("{other:?}"),
    }
    match run(case("□(x ≤ 0.9)")).0 {
        Verdict::Violated(w) => assert!(
            w.index == 15 && (w.margin - (0.9 - 1.0)).abs() <= 1e-12,
            "{w:?}"
        ),
        other => panic!("{other:?}"),
    }
    // settlingMargin(peak:): margin 0.02 − e^{−ζω·kπ/ω_d} at the k-th extremum, ζ = 0.1, ω = 2.
    let (zeta, omega) = (0.1f64, 2.0f64);
    let omega_d = omega * (1.0 - zeta * zeta).sqrt();
    for (peak, text) in [(13.0, "◇[≤ 00:00:20.523]"), (12.0, "◇[≤ 00:00:18.944]")] {
        let expected = 0.02 - (-zeta * omega * peak * std::f64::consts::PI / omega_d).exp();
        let (verdict, r) = run(case(text));
        assert!(
            (r.lower - expected).abs() <= 1e-12,
            "{peak}: {r:?} vs {expected}"
        );
        assert_eq!(r.lower.to_bits(), r.upper.to_bits());
        match verdict {
            Verdict::Satisfied {
                margin,
                scope: Scope::AnyExtension,
            } if peak == 13.0 => {
                assert!((margin - expected).abs() <= 1e-12 && expected > 0.0);
            }
            Verdict::Violated(w) if peak == 12.0 => {
                assert!(
                    w.index == 0 && (w.margin - expected).abs() <= 1e-12 && expected < 0.0,
                    "{w:?}"
                );
            }
            other => panic!("peak {peak}: {other:?}"),
        }
    }
}
