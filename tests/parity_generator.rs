// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: `Xoshiro256StarStar` (fixture
//! `generator.json`). Per case: the state after construction, the first 64
//! `next_u64` and the first 64 `next_f64` from fresh copies, each with the state after. All compared exactly.
//!
//! Excluded fields: none.

mod parity;

use parity::{Diff, array_at, field, generator_of, u64_of};
use serde_json::Value;

const FAMILY: &str = "generator";

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let start = generator_of(case);
    d.state("initial_state", field(case, "initial_state"), &start);

    let mut words = start.clone();
    let expected = array_at(case, "next_u64");
    d.eq("next_u64 count", 64, expected.len());
    for (i, v) in expected.iter().enumerate() {
        d.eq(format!("next_u64[{i}]"), u64_of(v), words.next_u64());
    }
    d.state("state_after_u64", field(case, "state_after_u64"), &words);

    let mut doubles = start;
    let expected = array_at(case, "next_double");
    d.eq("next_double count", 64, expected.len());
    for (i, v) in expected.iter().enumerate() {
        d.bits(format!("next_double[{i}]"), v, doubles.next_f64());
    }
    d.state(
        "state_after_double",
        field(case, "state_after_double"),
        &doubles,
    );
    d.done()
}

#[test]
fn generator_matches_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 7);
    parity::compare_all(FAMILY, &fixture, compare);
}

#[test]
fn generator_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    let mut case = fixture.cases[0].clone();
    let word = u64_of(&case["next_u64"][5]);
    case["next_u64"][5] = Value::String(word.wrapping_add(1).to_string());
    let found = compare(&case);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("next_u64[5]"));
}

#[test]
fn reader_rejects_bad_fixtures() {
    parity::check_reader_rejects(FAMILY);
}
