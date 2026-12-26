// Copyright (c) 2026 the Sarita project authors

//! Expressions: the documented evaluation order (post-order, left before right, one rounding per node, no
//! reassociation), comparisons, `min`/`max` with NaN, IEEE division, the event terms, and their errors.

#![cfg(feature = "scenario")]

use sarita_sim::scenario::{Env, EvalError, Expr, VarName};
use std::cell::RefCell;

/// An environment that records the order in which variables are read.
struct Recording {
    reads: RefCell<Vec<String>>,
    event: Option<(Vec<f64>, String)>,
}

impl Recording {
    fn new() -> Self {
        Self {
            reads: RefCell::new(Vec::new()),
            event: None,
        }
    }
}

impl Env for Recording {
    fn var(&self, v: &VarName) -> Result<f64, EvalError> {
        self.reads.borrow_mut().push(v.name.clone());
        Ok(match v.name.as_str() {
            "a" => 0.1,
            "b" => 0.2,
            "c" => 0.3,
            "big" => 1e16,
            _ => return Err(EvalError::Variable(v.name.clone())),
        })
    }
    fn event_values(&self) -> Result<Vec<f64>, EvalError> {
        self.event
            .as_ref()
            .map(|e| e.0.clone())
            .ok_or(EvalError::NoEvent)
    }
    fn event_description(&self) -> Result<&str, EvalError> {
        self.event
            .as_ref()
            .map(|e| e.1.as_str())
            .ok_or(EvalError::NoEvent)
    }
    fn time(&self) -> f64 {
        2.5
    }
}

fn parse(json: &str) -> Expr {
    serde_json::from_str(json).expect("expression JSON")
}

fn v(name: &str) -> String {
    format!(r#"{{"var":{{"system":"s","name":"{name}"}}}}"#)
}

#[test]
fn addition_is_evaluated_as_written_without_reassociation() {
    let env = Recording::new();
    let left = parse(&format!(
        r#"{{"add":[{{"add":[{},{}]}},{}]}}"#,
        v("a"),
        v("b"),
        v("c")
    ));
    let right = parse(&format!(
        r#"{{"add":[{},{{"add":[{},{}]}}]}}"#,
        v("a"),
        v("b"),
        v("c")
    ));
    let l = left.eval(&env).expect("eval");
    let r = right.eval(&env).expect("eval");
    assert_eq!(l.to_bits(), ((0.1_f64 + 0.2) + 0.3).to_bits());
    assert_eq!(r.to_bits(), (0.1_f64 + (0.2 + 0.3)).to_bits());
    assert_ne!(
        l.to_bits(),
        r.to_bits(),
        "the two trees round differently, as IEEE says"
    );
    let big = parse(&format!(
        r#"{{"sub":[{{"add":[{},{{"const":1.0}}]}},{}]}}"#,
        v("big"),
        v("big")
    ));
    assert_eq!(
        big.eval(&env),
        Ok(0.0),
        "(1e16 + 1) - 1e16 rounds at the inner node: no folding"
    );
}

#[test]
fn operands_are_read_left_to_right_in_post_order() {
    let env = Recording::new();
    let e = parse(&format!(
        r#"{{"mul":[{{"sub":[{},{}]}},{{"max":[{},{{"neg":{}}}]}}]}}"#,
        v("a"),
        v("b"),
        v("c"),
        v("big")
    ));
    let value = e.eval(&env).expect("eval");
    assert_eq!(*env.reads.borrow(), ["a", "b", "c", "big"]);
    assert_eq!(
        value.to_bits(),
        ((0.1_f64 - 0.2) * 0.3_f64.max(-1e16)).to_bits()
    );
    // The walk visits nodes in the same order, with JSON paths.
    let mut paths = Vec::new();
    e.walk::<()>("x", &mut |node, path| {
        if let Expr::Var(var) = node {
            paths.push(format!("{path}={}", var.name));
        }
        Ok(())
    })
    .expect("walk");
    assert_eq!(
        paths,
        [
            "x.mul[0].sub[0]=a",
            "x.mul[0].sub[1]=b",
            "x.mul[1].max[0]=c",
            "x.mul[1].max[1].neg=big"
        ]
    );
}

#[test]
fn comparisons_min_max_division_and_abs_follow_ieee() {
    let env = Recording::new();
    let eval = |json: &str| parse(json).eval(&env).expect("eval");
    let nan = r#"{"div":[{"const":0.0},{"const":0.0}]}"#;
    assert!(eval(nan).is_nan());
    assert_eq!(
        eval(r#"{"div":[{"const":1.0},{"const":0.0}]}"#),
        f64::INFINITY
    );
    assert_eq!(
        eval(r#"{"div":[{"const":-1.0},{"const":0.0}]}"#),
        f64::NEG_INFINITY
    );
    assert_eq!(
        eval(&format!(r#"{{"min":[{nan},{{"const":3.0}}]}}"#)),
        3.0,
        "min ignores a NaN operand"
    );
    assert_eq!(eval(&format!(r#"{{"max":[{{"const":3.0}},{nan}]}}"#)), 3.0);
    for (op, expected) in [
        ("lt", 1.0),
        ("le", 1.0),
        ("gt", 0.0),
        ("ge", 0.0),
        ("eq", 0.0),
        ("ne", 1.0),
    ] {
        assert_eq!(
            eval(&format!(r#"{{"{op}":[{{"const":1.0}},{{"const":2.0}}]}}"#)),
            expected,
            "{op}"
        );
        let with_nan = eval(&format!(r#"{{"{op}":[{nan},{nan}]}}"#));
        assert_eq!(
            with_nan,
            if op == "ne" { 1.0 } else { 0.0 },
            "{op} with NaN"
        );
    }
    assert_eq!(eval(r#"{"abs":{"const":-2.5}}"#), 2.5);
    assert_eq!(
        eval(r#"{"neg":{"const":0.0}}"#).to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(eval(r#""time""#), 2.5);
    assert_eq!(
        eval(r#"{"const":"7ff0000000000000"}"#),
        f64::INFINITY,
        "the fixtures' hex form"
    );
}

#[test]
fn event_terms_read_the_dispatched_event_and_fail_typed_without_one() {
    let mut env = Recording::new();
    let value = parse(r#"{"event_value":1}"#);
    let number = parse(r#""event_number""#);
    assert_eq!(value.eval(&env), Err(EvalError::NoEvent));
    assert_eq!(number.eval(&env), Err(EvalError::NoEvent));
    env.event = Some((vec![1.5, -0.25], "-0.5".to_string()));
    assert_eq!(value.eval(&env), Ok(-0.25));
    assert_eq!(number.eval(&env), Ok(-0.5));
    assert_eq!(
        parse(r#"{"event_value":2}"#).eval(&env),
        Err(EvalError::EventValueMissing { index: 2, len: 2 })
    );
    env.event = Some((vec![], "two".to_string()));
    assert_eq!(
        number.eval(&env),
        Err(EvalError::NotANumber("two".to_string()))
    );
    assert!(matches!(
        parse(&v("nope")).eval(&env),
        Err(EvalError::Variable(_))
    ));
}

#[test]
fn expressions_round_trip_through_json() {
    let text = format!(
        r#"{{"ge":[{{"abs":{{"div":[{},{{"const":3.0}}]}}}},{{"min":["time",{{"event_value":0}}]}}]}}"#,
        v("a")
    );
    let e = parse(&text);
    let again: Expr =
        serde_json::from_str(&serde_json::to_string(&e).expect("write")).expect("read");
    assert_eq!(e, again);
    assert!(
        serde_json::from_str::<Expr>(r#"{"pow":[{"const":1},{"const":2}]}"#).is_err(),
        "nothing else"
    );
}
