// Copyright (c) 2026 the Sarita project authors

//! Shared reader for the Swift-recorded fixtures in `tests/fixtures/swift/` (prompt 12 P1, Rust half).
//!
//! Encoding (each file's `header.format`): a Double is the 16 lowercase hex digits of its bit pattern, a UInt64 a
//! decimal string, a time integer microseconds (keys ending in `_us`), other integers JSON numbers; a generator
//! state is `[s0, s1, s2, s3]` as decimal strings. Every reader panics on a malformed value: a fixture that cannot
//! be read is a failing test, never a skipped case.

#![allow(dead_code)]

use sarita_sim::{VirtualTime, Xoshiro256StarStar};
use serde_json::Value;
use std::fmt::Debug;
use std::path::PathBuf;

/// The only fixture schema this reader knows.
pub const SCHEMA: i64 = 1;

/// One fixture file: its header and its cases.
pub struct Fixture {
    pub header: Value,
    pub cases: Vec<Value>,
}

/// The path of a family's fixture file.
pub fn path(family: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/swift")
        .join(format!("{family}.json"))
}

/// Reads and checks a family's fixture text: fails on a missing file (via [`load`]), an unknown schema, another
/// family's file or an empty `cases`.
pub fn parse(family: &str, text: &str) -> Result<Fixture, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("{family}: not JSON: {e}"))?;
    let header = root
        .get("header")
        .cloned()
        .ok_or(format!("{family}: no header"))?;
    match header.get("schema").and_then(Value::as_i64) {
        Some(SCHEMA) => {}
        other => return Err(format!("{family}: unknown schema {other:?}")),
    }
    if header.get("family").and_then(Value::as_str) != Some(family) {
        return Err(format!(
            "{family}: header names family {:?}",
            header.get("family")
        ));
    }
    let cases = root
        .get("cases")
        .and_then(Value::as_array)
        .cloned()
        .ok_or(format!("{family}: no cases array"))?;
    if cases.is_empty() {
        return Err(format!("{family}: empty cases"));
    }
    Ok(Fixture { header, cases })
}

/// Loads a family's fixture; panics on any problem [`parse`] reports or a missing file.
pub fn load(family: &str) -> Fixture {
    let file = path(family);
    let text = std::fs::read_to_string(&file)
        .unwrap_or_else(|e| panic!("missing fixture {}: {e}", file.display()));
    parse(family, &text).unwrap_or_else(|e| panic!("{e}"))
}

/// Runs `compare` on every case, fails with every mismatch found, and checks that every case was compared.
pub fn compare_all(family: &str, fixture: &Fixture, compare: impl Fn(&Value) -> Vec<String>) {
    let mut compared = 0usize;
    let mut failures = Vec::new();
    for (k, case) in fixture.cases.iter().enumerate() {
        for m in compare(case) {
            failures.push(format!("{family} case {k}: {m}"));
        }
        compared += 1;
    }
    assert_eq!(
        compared,
        fixture.cases.len(),
        "{family}: not every case was compared"
    );
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The bit pattern of `x` as Swift's exporter writes it.
pub fn hex(x: f64) -> String {
    format!("{:016x}", x.to_bits())
}

pub fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key)
        .unwrap_or_else(|| panic!("missing key {key:?} in {v}"))
}

pub fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    field(v, key)
        .as_str()
        .unwrap_or_else(|| panic!("{key:?} is not a string"))
}

/// A Double from its 16 hex digits.
pub fn f64_of(v: &Value) -> f64 {
    let s = v
        .as_str()
        .unwrap_or_else(|| panic!("double {v} is not a string"));
    assert_eq!(s.len(), 16, "double {s:?} is not 16 hex digits");
    f64::from_bits(u64::from_str_radix(s, 16).unwrap_or_else(|e| panic!("double {s:?}: {e}")))
}

pub fn f64_at(v: &Value, key: &str) -> f64 {
    f64_of(field(v, key))
}

/// A UInt64 from its decimal string.
pub fn u64_of(v: &Value) -> u64 {
    let s = v
        .as_str()
        .unwrap_or_else(|| panic!("u64 {v} is not a string"));
    s.parse().unwrap_or_else(|e| panic!("u64 {s:?}: {e}"))
}

pub fn int_of(v: &Value) -> i64 {
    v.as_i64()
        .unwrap_or_else(|| panic!("{v} is not an integer"))
}

pub fn int_at(v: &Value, key: &str) -> i64 {
    int_of(field(v, key))
}

pub fn bool_at(v: &Value, key: &str) -> bool {
    field(v, key)
        .as_bool()
        .unwrap_or_else(|| panic!("{key:?} is not a bool"))
}

pub fn array_at<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    field(v, key)
        .as_array()
        .unwrap_or_else(|| panic!("{key:?} is not an array"))
}

/// A time in integer microseconds (Swift `VirtualTime`) as a Rust time (ns ticks).
pub fn time_of(v: &Value) -> VirtualTime {
    let us = u64::try_from(int_of(v)).unwrap_or_else(|_| panic!("negative time {v}"));
    VirtualTime::from_micros(us).unwrap_or_else(|e| panic!("time {us} µs: {e}"))
}

pub fn time_at(v: &Value, key: &str) -> VirtualTime {
    time_of(field(v, key))
}

/// A time or `null`.
pub fn opt_time_of(v: &Value) -> Option<VirtualTime> {
    if v.is_null() { None } else { Some(time_of(v)) }
}

/// A Rust time as whole microseconds, for comparing with Swift; `None` if it is not a whole microsecond.
pub fn us_of(t: VirtualTime) -> Option<i64> {
    if t.is_whole_micros() {
        i64::try_from(t.as_micros()).ok()
    } else {
        None
    }
}

/// A generator state `[s0, s1, s2, s3]`.
pub fn state_of(v: &Value) -> [u64; 4] {
    let words: Vec<u64> = v
        .as_array()
        .unwrap_or_else(|| panic!("state {v} is not an array"))
        .iter()
        .map(u64_of)
        .collect();
    words
        .try_into()
        .unwrap_or_else(|w: Vec<u64>| panic!("state has {} words", w.len()))
}

pub fn state_words(g: &Xoshiro256StarStar) -> [u64; 4] {
    let (a, b, c, d) = g.state();
    [a, b, c, d]
}

/// The case's generator: `seed` (`Xoshiro256StarStar(seed:)`) or `state` (`init(s0:s1:s2:s3:)`).
pub fn generator_of(case: &Value) -> Xoshiro256StarStar {
    if let Some(seed) = case.get("seed") {
        return Xoshiro256StarStar::new(u64_of(seed));
    }
    let [a, b, c, d] = state_of(field(case, "state"));
    Xoshiro256StarStar::from_state(a, b, c, d)
}

/// Collects mismatches between Swift's recorded values and Rust's.
#[derive(Default)]
pub struct Diff(pub Vec<String>);

impl Diff {
    pub fn eq<T: PartialEq + Debug>(&mut self, what: impl AsRef<str>, swift: T, rust: T) {
        if swift != rust {
            self.0
                .push(format!("{}: swift {swift:?}, rust {rust:?}", what.as_ref()));
        }
    }

    /// Bit-exact Double comparison against the recorded hex.
    pub fn bits(&mut self, what: impl AsRef<str>, swift: &Value, rust: f64) {
        let expected = swift.as_str().unwrap_or("<not a string>");
        let got = hex(rust);
        if expected != got {
            self.0.push(format!(
                "{}: swift {expected} ({}), rust {got} ({rust:?})",
                what.as_ref(),
                f64_of(swift)
            ));
        }
    }

    /// A generator state against the recorded `[s0, s1, s2, s3]`.
    pub fn state(&mut self, what: impl AsRef<str>, swift: &Value, rust: &Xoshiro256StarStar) {
        self.eq(what, state_of(swift), state_words(rust));
    }

    pub fn fail(&mut self, what: impl Into<String>) {
        self.0.push(what.into());
    }

    pub fn done(self) -> Vec<String> {
        self.0
    }
}

/// The reader's own checks: unknown schema, wrong family and empty cases fail.
pub fn check_reader_rejects(family: &str) {
    let ok = format!("{{\"cases\":[{{}}],\"header\":{{\"schema\":1,\"family\":\"{family}\"}}}}");
    assert!(parse(family, &ok).is_ok());
    let schema = ok.replace("\"schema\":1", "\"schema\":2");
    assert!(parse(family, &schema).is_err(), "unknown schema accepted");
    let empty = ok.replace("[{}]", "[]");
    assert!(parse(family, &empty).is_err(), "empty cases accepted");
    let other = ok.replace(&format!("\"{family}\""), "\"other\"");
    assert!(parse(family, &other).is_err(), "another family accepted");
    let missing = std::panic::catch_unwind(|| load("no_such_family"));
    assert!(missing.is_err(), "missing file accepted");
}
