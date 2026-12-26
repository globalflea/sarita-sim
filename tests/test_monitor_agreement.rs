// Copyright (c) 2026 the Sarita project authors

//! Property-based gates for the online monitor, after the Swift reference's `PropertyBasedGateTests` and its
//! `RandomFormulas` generator (three Boolean atoms and one real signal, windows of 0, 1, 2 and 5 ms around sample
//! gaps of 0 to 3 ms), restricted to bounded operators.
//!
//! | Swift test (file)                                     | Rust test                                       |
//! | :---------------------------------------------------- | :---------------------------------------------- |
//! | (none: new gate) online vs offline agreement          | `online_status_agrees_with_offline_at_every_prefix` |
//! | (none: new gate) save / rewind                        | `save_and_restore_replays_identically`, `a_cloned_monitor_is_a_keyframe` |
//! | `HybridMonitorScrubTests`, `DEVSMonitorScrubTests`    | `test_hybrid_monitor_scrub.rs`, `test_devs_monitor_scrub.rs` |
//!
//! Proptest runs with a fixed seed and no failure persistence, so every run checks the same cases.

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::verification::{
    MonitorStep, SimProperty, StepProperty, TemporalFormula as F, Tolerance, TraceEvaluator,
    TraceMonitor, TraceSample, Verdict,
};
use sarita_sim::{SimObservation, SimObservationPoint, VirtualTime};

#[derive(Debug, Clone, PartialEq)]
struct GateState {
    bits: u8,
    x: f64,
}

fn config(cases: u32) -> Config {
    Config {
        cases,
        rng_seed: RngSeed::Fixed(0x4D45_5249_4449_414E),
        failure_persistence: None,
        ..Config::default()
    }
}

fn atom(k: usize) -> F<GateState> {
    match k {
        0..=2 => {
            let name = ["p", "q", "r"][k];
            F::atom(SimProperty::boolean(name, move |s: &GateState| {
                s.bits & (1 << k) != 0
            }))
        }
        3 => F::atom(SimProperty::at_most("x ≤ 0.5", 0.5, |s: &GateState| s.x)),
        _ => F::atom(SimProperty::at_least("x ≥ -0.3", -0.3, |s: &GateState| s.x)),
    }
}

fn window() -> impl Strategy<Value = VirtualTime> {
    prop::sample::select(vec![0_u64, 1_000, 2_000, 5_000])
        .prop_map(|us| VirtualTime::from_micros(us).unwrap_or(VirtualTime::ZERO))
}

/// Bounded formulas of depth ≤ 4: the operators of `RandomFormulas` an online monitor accepts.
fn bounded_formula() -> impl Strategy<Value = F<GateState>> {
    let leaf = (0_usize..5).prop_map(atom);
    leaf.prop_recursive(4, 24, 2, |inner| {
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

/// `count` samples 0–3 ms apart (equal times included); `x` is NaN about once in 40 samples.
fn trace(max: usize) -> impl Strategy<Value = Vec<TraceSample<GateState>>> {
    let x = prop_oneof![39 => -0.8_f64..0.8, 1 => Just(f64::NAN)];
    prop::collection::vec((0_u64..4, 0_u8..8, x), 0..=max).prop_map(|steps| {
        let mut micros = 0;
        steps
            .into_iter()
            .enumerate()
            .map(|(k, (gap, bits, x))| {
                if k > 0 {
                    micros += gap * 1_000;
                }
                let time = VirtualTime::from_micros(micros).unwrap_or(VirtualTime::ZERO);
                TraceSample::new(time, GateState { bits, x })
            })
            .collect()
    })
}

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
    #![proptest_config(config(600))]

    /// After every sample k, the monitor's status for a bounded formula f has the kind of the offline verdict of
    /// `□f` on the first k samples (horizon: the last sample, the monitor's own); a violation, once reached, never
    /// changes (same witness); a satisfied margin is a lower bound of the offline one (the monitor keeps the lower
    /// bound of each index when it settles it, the offline pass the final robustness).
    #[test]
    fn online_status_agrees_with_offline_at_every_prefix(
        formula in bounded_formula(),
        samples in trace(16),
    ) {
        let always = F::always(formula.clone());
        let named = vec![("f".to_owned(), formula)];
        let mut monitor = TraceMonitor::new(vec![], vec![], named, false).unwrap();
        let offline = TraceEvaluator::new(None);
        let mut first_witness = None;
        for k in 0..=samples.len() {
            if k > 0 {
                let sample = &samples[k - 1];
                monitor.observe(&observation(k - 1, sample), sample.state.clone()).unwrap();
            }
            let online = monitor.finish().unwrap().remove(0).verdict;
            let expected = offline.evaluate(&always, &samples[..k]).unwrap();
            prop_assert_eq!(kind(&online), kind(&expected), "after {} samples: {:?} vs {:?}", k, online, expected);
            if let (Verdict::Satisfied { margin: on, .. }, Verdict::Satisfied { margin: off, .. }) =
                (&online, &expected)
            {
                prop_assert!(on <= off, "online margin {} above offline {}", on, off);
            }
            if let Some(before) = &first_witness {
                prop_assert_eq!(format!("{:?}", online.witness()), format!("{:?}", Some(before)));
            } else if let Some(witness) = online.witness() {
                first_witness = Some(witness.clone());
            }
        }
    }

    /// Saving at sample k, feeding the rest, restoring and feeding the same samples again gives identical statuses.
    #[test]
    fn save_and_restore_replays_identically(
        formula in bounded_formula(),
        samples in trace(20),
        cut in 0_usize..21,
    ) {
        let mut monitor = gate_monitor(formula);
        let cut = cut.min(samples.len());
        for (k, sample) in samples[..cut].iter().enumerate() {
            monitor.observe(&observation(k, sample), sample.state.clone()).unwrap();
        }
        let saved = monitor.save();
        let first = feed(&mut monitor, &samples, cut);
        monitor.restore(saved).unwrap();
        prop_assert_eq!(monitor.observation_count(), cut);
        let second = feed(&mut monitor, &samples, cut);
        prop_assert_eq!(first, second);
    }
}

/// A monitor with an invariant, a step property and the bounded formula, not stopping at violations.
fn gate_monitor(formula: F<GateState>) -> TraceMonitor<GateState> {
    let invariant = SimProperty::at_most("x ≤ 0.7", 0.7, |s: &GateState| s.x);
    let step = StepProperty::<GateState, MonitorStep>::new(
        "x rises slowly",
        Tolerance::absolute(0.5, "gate"),
        |a: &GateState, _, b: &GateState| a.x - b.x,
    );
    let named = vec![("f".to_owned(), formula)];
    TraceMonitor::new(vec![invariant], vec![step], named, false).unwrap()
}

/// Feeds `samples[from..]`, returning after each the stop flag, the first violation and every report.
fn feed(
    monitor: &mut TraceMonitor<GateState>,
    samples: &[TraceSample<GateState>],
    from: usize,
) -> Vec<String> {
    let mut statuses = Vec::new();
    for (k, sample) in samples.iter().enumerate().skip(from) {
        let stop = monitor.observe(&observation(k, sample), sample.state.clone());
        let reports = monitor.finish();
        // Debug text, so NaN margins compare equal.
        statuses.push(format!(
            "{stop:?} {:?} {reports:?}",
            monitor.first_violation()
        ));
    }
    statuses
}

#[test]
fn a_cloned_monitor_is_a_keyframe() {
    let formula = F::eventually_within(VirtualTime::from_micros(2_000).unwrap(), atom(0));
    let samples: Vec<_> = (0..30_u64)
        .map(|k| {
            let state = GateState {
                bits: u8::from(k % 3 == 0),
                x: (k as f64 / 10.0).sin(),
            };
            TraceSample::new(VirtualTime::from_micros(k * 1_000).unwrap(), state)
        })
        .collect();
    let mut monitor = gate_monitor(formula);
    feed(&mut monitor, &samples[..10], 0);
    let keyframe = monitor.clone();
    let first = feed(&mut monitor, &samples, 10);
    monitor = keyframe;
    assert_eq!(feed(&mut monitor, &samples, 10), first);
}
