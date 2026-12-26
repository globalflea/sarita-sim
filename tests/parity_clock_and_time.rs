// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: `VirtualTime.seconds(_:)`, `VirtualTime * Double` and a scripted
//! `SimulationClock` (fixture `clock_and_time.json`). Rust:
//! `VirtualTime::from_secs_f64`, `VirtualTime::scaled`, `SimulationClock::with_max_duration`. Times compared exactly
//! in µs; every Rust result must also be a whole µs.
//!
//! | Field | Rule | Reason |
//! | :--- | :--- | :--- |
//! | `microseconds` of a `seconds` case above 2^64 ns (3 cases: 1e12 + 0.5 s, 9_223_372_036_853.5 s, 9_223_372_036_854.0 s) | Rust must return `SimError::TimeOverflow` | Rust time is `u64` ns (about 584 years), Swift `Int64` µs. |
//!
//! The scripted clock drives the real `SimulationClock`: `step` is `SimulationClock::step`, `set_mode_stepped` is
//! `set_mode(Stepped)`, `restore_snapshot` restores the mode with the time; `time_us`, `is_paused` and `mode` after
//! every op are compared exactly with the clock's own state, and the script is pinned at 19 steps.

mod parity;

use parity::{Diff, array_at, f64_at, field, int_at, opt_time_of, str_of, time_at, us_of};
use sarita_sim::{ClockSnapshot, SimError, SimulationClock, SimulationClockMode, VirtualTime};
use serde_json::{Value, json};

const FAMILY: &str = "clock_and_time";

fn seconds_case(case: &Value, d: &mut Diff) {
    let seconds = f64_at(case, "seconds");
    let swift_us = int_at(case, "microseconds");
    let rust = VirtualTime::from_secs_f64(seconds);
    let fits = u64::try_from(swift_us).is_ok_and(|us| us.checked_mul(1_000).is_some());
    if fits {
        d.eq(
            format!("seconds({seconds:e}) µs"),
            Ok(Some(swift_us)),
            rust.map(us_of),
        );
    } else {
        d.eq(
            format!("seconds({seconds:e}) (D1 overflow)"),
            Err(SimError::TimeOverflow),
            rust.map(us_of),
        );
    }
}

fn scale_case(case: &Value, d: &mut Diff) {
    let factor = f64_at(case, "factor");
    let start = time_at(case, "microseconds");
    let expected = int_at(case, "result_us");
    let rust = start.scaled(factor).map(us_of);
    d.eq(
        format!("{} µs * {factor:e}", int_at(case, "microseconds")),
        Ok(Some(expected)),
        rust,
    );
}

/// Swift's encoding of a `SimulationClockMode`.
fn mode_json(mode: SimulationClockMode) -> Value {
    match mode {
        SimulationClockMode::EventDriven => json!("event_driven"),
        SimulationClockMode::Stepped { quantum } => json!({ "stepped_quantum_us": us_of(quantum) }),
    }
}

fn clock_case(case: &Value, d: &mut Diff) {
    let mut clock = SimulationClock::with_max_duration(time_at(case, "max_duration_us"));
    let mut saved: Option<ClockSnapshot> = None;
    let steps = array_at(case, "steps");
    d.eq("clock steps", 19, steps.len());
    for (i, step) in steps.iter().enumerate() {
        let op = str_of(step, "op");
        let argument = opt_time_of(field(step, "argument_us"));
        let arg = || argument.unwrap_or_else(|| panic!("step {i} ({op}) has no argument"));
        let result = match op {
            "init" => Ok(clock.now()),
            "advance" => clock.advance_to(arg()),
            "tick" => clock.tick(arg()),
            "step" => clock.step(),
            "pause" => {
                clock.pause();
                Ok(clock.now())
            }
            "resume" => {
                clock.resume();
                Ok(clock.now())
            }
            "snapshot" => {
                saved = Some(clock.snapshot());
                Ok(clock.now())
            }
            "restore_snapshot" => {
                let snapshot = saved.expect("a snapshot before restore");
                clock.restore(&snapshot);
                Ok(clock.now())
            }
            "set_mode_stepped" => {
                clock.set_mode(SimulationClockMode::Stepped { quantum: arg() });
                Ok(clock.now())
            }
            "seek" => {
                clock.seek(arg());
                Ok(clock.now())
            }
            "reset" => {
                clock.reset();
                Ok(clock.now())
            }
            other => {
                d.fail(format!("step {i}: unknown op {other:?}"));
                continue;
            }
        };
        if let Err(e) = result {
            d.fail(format!("step {i} ({op}): {e}"));
        }
        d.eq(
            format!("step {i} ({op}) time_us"),
            Some(int_at(step, "time_us")),
            us_of(clock.now()),
        );
        d.eq(
            format!("step {i} ({op}) is_paused"),
            parity::bool_at(step, "is_paused"),
            clock.is_paused(),
        );
        d.eq(
            format!("step {i} ({op}) mode"),
            field(step, "mode"),
            &mode_json(clock.mode()),
        );
    }
}

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    match str_of(case, "kind") {
        "seconds" => seconds_case(case, &mut d),
        "scale" => scale_case(case, &mut d),
        "clock" => clock_case(case, &mut d),
        other => d.fail(format!("unknown kind {other:?}")),
    }
    d.done()
}

#[test]
fn clock_and_time_match_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 55);
    parity::compare_all(FAMILY, &fixture, compare);
    let kinds = |k: &str| fixture.cases.iter().filter(|c| c["kind"] == k).count();
    assert_eq!(
        (kinds("seconds"), kinds("scale"), kinds("clock")),
        (40, 14, 1)
    );
    let overflowing = fixture
        .cases
        .iter()
        .filter(|c| {
            c["kind"] == "seconds"
                && c["microseconds"]
                    .as_i64()
                    .is_some_and(|us| us > 18_446_744_073_709_551)
        })
        .count();
    assert_eq!(
        overflowing, 3,
        "the D1 exclusion covers exactly three cases"
    );
}

#[test]
fn clock_and_time_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    let mut case = fixture.cases[4].clone();
    assert_eq!(case["kind"], "seconds");
    let us = case["microseconds"].as_i64().expect("µs");
    case["microseconds"] = Value::from(us + 1);
    assert_eq!(compare(&case).len(), 1);

    let mut clock = fixture.cases.last().expect("clock case").clone();
    clock["steps"][9]["time_us"] = Value::from(4_000_001);
    let found = compare(&clock);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("step 9 (step) time_us"));

    // The restored mode comes from the clock: Swift's event-driven mode after `restore_snapshot` is checked.
    let mut clock = fixture.cases.last().expect("clock case").clone();
    assert_eq!(clock["steps"][16]["op"], "restore_snapshot");
    clock["steps"][16]["mode"] = json!({ "stepped_quantum_us": 250_000 });
    let found = compare(&clock);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("step 16 (restore_snapshot) mode"));

    // A shortened script is detected.
    let mut clock = fixture.cases.last().expect("clock case").clone();
    clock["steps"].as_array_mut().expect("steps").pop();
    let found = compare(&clock);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("clock steps"));
}
