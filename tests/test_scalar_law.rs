// Copyright (c) 2026 the Sarita project authors

//! The kernel's `ScalarLaw` trait: plain laws (a struct with fields, a table) implement it,
//! and the provided duration draw is Swift's `sampleDuration`: two clamped
//! uniform draws, Box–Muller `z`, the law at `u` and `z`, `max(0, s)`, rounding to whole microseconds; Swift's trap
//! on a huge value is a typed error.

use sarita_sim::{
    LawState, SampleError, ScalarLaw, SimError, VirtualTime, Xoshiro256StarStar, draw_law_variates,
    duration_from_seconds, with_variates,
};
use std::convert::Infallible;

/// A struct law: an exponential inter-arrival time by inverse transform, `-ln(u) / rate`.
struct Exponential {
    rate: f64,
}

impl ScalarLaw for Exponential {
    type Error = Infallible;

    fn evaluate(&self, _time: VirtualTime, state: &LawState) -> Result<f64, Infallible> {
        Ok(-state.get("u").copied().unwrap_or(0.5).ln() / self.rate)
    }
}

/// A table law: a piecewise-constant intensity by time of day (seconds at which each value starts), scaled by a
/// state value; an error outside the table or without the state value.
struct Table {
    rows: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum TableError {
    BeforeFirstRow(f64),
    MissingState(&'static str),
}

impl ScalarLaw for Table {
    type Error = TableError;

    fn evaluate(&self, time: VirtualTime, state: &LawState) -> Result<f64, TableError> {
        let t = time.as_secs_f64();
        let row = self.rows.iter().rev().find(|(start, _)| *start <= t);
        let scale = state
            .get("servers")
            .ok_or(TableError::MissingState("servers"))?;
        row.map(|(_, v)| v * scale)
            .ok_or(TableError::BeforeFirstRow(t))
    }
}

fn state(pairs: &[(&str, f64)]) -> LawState {
    pairs.iter().map(|&(k, v)| (k.to_string(), v)).collect()
}

fn secs(s: u64) -> VirtualTime {
    VirtualTime::from_secs(s).unwrap()
}

#[test]
fn a_table_law_evaluates_and_reports_its_own_errors() {
    let law = Table {
        rows: vec![(10.0, 2.0), (20.0, 5.0)],
    };
    let two = state(&[("servers", 2.0)]);
    assert_eq!(law.evaluate(secs(15), &two), Ok(4.0));
    assert_eq!(law.evaluate(secs(25), &two), Ok(10.0));
    assert_eq!(
        law.evaluate(secs(5), &two),
        Err(TableError::BeforeFirstRow(5.0))
    );
    assert_eq!(
        law.evaluate(secs(15), &LawState::new()),
        Err(TableError::MissingState("servers"))
    );
    // The draw's error carries the law's error, and the generator still moved by two draws.
    let mut rng = Xoshiro256StarStar::new(7);
    let mut expected = rng.clone();
    expected.next_u64();
    expected.next_u64();
    assert_eq!(
        law.sample_duration(secs(5), &two, &mut rng),
        Err(SampleError::Law(TableError::BeforeFirstRow(5.0)))
    );
    assert_eq!(rng, expected);
    // A table value is seconds: 4 s at 15 s with two servers.
    assert_eq!(law.sample_duration(secs(15), &two, &mut rng), Ok(secs(4)));
}

#[test]
fn the_duration_draw_is_swifts_and_consumes_two_draws() {
    let law = Exponential { rate: 2.0 };
    let mut rng = Xoshiro256StarStar::new(12_345);
    let mut copy = rng.clone();
    let d = law
        .sample_duration(VirtualTime::ZERO, &LawState::new(), &mut rng)
        .unwrap();
    // By hand: two draws, clamps, then `-ln(u) / 2` seconds rounded to microseconds.
    let u = copy.next_f64().clamp(1e-12, 1.0 - 1e-12);
    copy.next_f64();
    let micros = ((-u.ln() / 2.0) * 1_000_000.0).round() as u64;
    assert_eq!(d, VirtualTime::from_micros(micros).unwrap());
    assert_eq!(rng, copy, "exactly two draws");
    assert!(d.is_whole_micros());
}

#[test]
fn equal_seeds_give_equal_durations() {
    let law = Exponential { rate: 0.5 };
    let run = |seed| {
        let mut rng = Xoshiro256StarStar::new(seed);
        (0..100)
            .map(|_| {
                law.sample_duration(secs(1), &LawState::new(), &mut rng)
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(42), run(42));
    assert_ne!(run(42), run(43));
}

#[test]
fn the_variates_are_clamped_and_replace_state_values() {
    // State (1, 0, 0, 0): the first draw is 0 and the second 2 · 2^-53, both below the clamp.
    let mut rng = Xoshiro256StarStar::from_state(1, 0, 0, 0);
    let (u, z) = draw_law_variates(&mut rng);
    assert_eq!(u.to_bits(), 1e-12f64.to_bits());
    let expected = (-2.0 * 1e-12f64.ln()).sqrt() * (2.0 * std::f64::consts::PI * 1e-12).cos();
    assert_eq!(z.to_bits(), expected.to_bits());
    let enriched = with_variates(&state(&[("u", 9.0), ("q", 1.0)]), (u, z));
    assert_eq!(enriched, state(&[("q", 1.0), ("u", u), ("z", z)]));
}

#[test]
fn seconds_become_whole_microseconds_as_swift_rounds() {
    let us = |m: u64| VirtualTime::from_micros(m).unwrap();
    assert_eq!(duration_from_seconds(2.5), Ok(us(2_500_000)));
    assert_eq!(duration_from_seconds(0.000_000_4), Ok(us(0)));
    assert_eq!(duration_from_seconds(0.000_001_6), Ok(us(2)));
    // Swift's `max(0.0, s)`: negative and -0.0 are zero.
    assert_eq!(duration_from_seconds(-3.0), Ok(VirtualTime::ZERO));
    assert_eq!(duration_from_seconds(-0.0), Ok(VirtualTime::ZERO));
    // Not a duration: typed errors (Swift traps on +infinity and on more than about 9.2e12 s).
    assert!(matches!(
        duration_from_seconds(f64::NAN),
        Err(SimError::InvalidTime(_))
    ));
    assert!(matches!(
        duration_from_seconds(f64::INFINITY),
        Err(SimError::InvalidTime(_))
    ));
    assert_eq!(duration_from_seconds(1e11), Err(SimError::TimeOverflow));
    assert_eq!(duration_from_seconds(1e13), Err(SimError::TimeOverflow));
    // The last whole second that fits: 18,446,744,073 s.
    assert_eq!(
        duration_from_seconds(18_446_744_073.0),
        Ok(secs(18_446_744_073))
    );
}

#[test]
fn a_huge_law_value_is_a_duration_error() {
    let law = Exponential { rate: 1e-20 };
    let mut rng = Xoshiro256StarStar::new(1);
    assert_eq!(
        law.sample_duration(VirtualTime::ZERO, &LawState::new(), &mut rng),
        Err(SampleError::Duration(SimError::TimeOverflow))
    );
}
