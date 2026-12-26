// Copyright (c) 2026 the Sarita project authors

//! The Swift reference's random formulas and the helpers of its property-based gates, ported draw for
//! draw: seeded with the same value, the generator yields the same formulas and traces as Swift's (Swift times are
//! µs, here the same instants in ns). Made-up state: three Boolean propositions and one real signal.

#![allow(dead_code)]

use crate::legacy_ltl::{evaluate, legacy_answer};
use sarita_sim::verification::{SimProperty, TemporalFormula as F, TraceSample};
use sarita_sim::{VirtualTime, Xoshiro256StarStar};
use std::collections::BTreeSet;

/// The gate state: propositions `p`, `q`, `r` as bits 0, 1, 2, and a real signal `x`.
#[derive(Debug, Clone, PartialEq)]
pub struct GateState {
    pub bits: u8,
    pub x: f64,
}

/// Window lengths in µs, around the sample spacing (0–3 ms) so windows close, stay open and hit boundaries.
pub const WINDOWS_US: [u64; 4] = [0, 1_000, 2_000, 5_000];
/// Gaps (µs) for extension samples: same instant, inside, at and past every window, and far past.
pub const GAPS_US: [u64; 5] = [0, 1_000, 3_000, 6_000, 1_000_000];

pub fn micros(us: u64) -> VirtualTime {
    VirtualTime::from_micros(us).expect("small time")
}

/// Atom `k`: 0–2 are `p`, `q`, `r`; 3 is `x ≤ 0.5`; 4 is `x ≥ -0.3`.
pub fn atom(k: usize) -> F<GateState> {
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

/// Swift's `RandomFormulas`: every draw in Swift's order.
pub struct RandomFormulas {
    rng: Xoshiro256StarStar,
}

impl RandomFormulas {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Xoshiro256StarStar::new(seed),
        }
    }

    /// `next % bound`, as Swift's `int(_:)`.
    pub fn int(&mut self, bound: usize) -> usize {
        (self.rng.next_u64() % bound as u64) as usize
    }

    /// A formula of depth ≤ `depth`. `legacy_only` keeps to the old engine's operators (no `WeakNext`); `real`
    /// mixes in real-valued atoms.
    pub fn formula(&mut self, depth: usize, legacy_only: bool, real: bool) -> F<GateState> {
        let atoms = if real { 5 } else { 3 };
        if depth <= 1 || self.int(4) == 0 {
            return atom(self.int(atoms));
        }
        let operators = if legacy_only { 12 } else { 13 };
        let window = micros(WINDOWS_US[self.int(WINDOWS_US.len())]);
        let sub = |s: &mut Self| s.formula(depth - 1, legacy_only, real);
        match self.int(operators) {
            0 => F::negated(sub(self)),
            1 => {
                let l = sub(self);
                F::and(l, sub(self))
            }
            2 => {
                let l = sub(self);
                F::or(l, sub(self))
            }
            3 => {
                let l = sub(self);
                F::implies(l, sub(self))
            }
            4 => F::next(sub(self)),
            5 => F::always(sub(self)),
            6 => F::eventually(sub(self)),
            7 => {
                let l = sub(self);
                F::until(l, sub(self))
            }
            8 => {
                let l = sub(self);
                F::weak_until(l, sub(self))
            }
            9 => F::eventually_within(window, sub(self)),
            10 => F::always_within(window, sub(self)),
            11 => {
                let trigger = sub(self);
                F::response(trigger, sub(self), Some(window))
            }
            _ => F::weak_next(sub(self)),
        }
    }

    /// One random sample 0–3 ms after `previous` (equal times included).
    pub fn sample(&mut self, previous: Option<VirtualTime>) -> TraceSample<GateState> {
        let time = match previous {
            Some(t) => t.saturating_add(micros(self.int(4) as u64 * 1_000)),
            None => VirtualTime::ZERO,
        };
        let bits = self.int(8) as u8;
        let x = self.rng.next_f64() * 1.6 - 0.8;
        TraceSample::new(time, GateState { bits, x })
    }

    pub fn trace(&mut self, count: usize) -> Vec<TraceSample<GateState>> {
        self.extend(&[], count, None)
    }

    /// `trace` followed by `count` random samples; with `gap_us`, the first new sample comes that long after the
    /// last (its draws are made all the same).
    pub fn extend(
        &mut self,
        trace: &[TraceSample<GateState>],
        count: usize,
        gap_us: Option<u64>,
    ) -> Vec<TraceSample<GateState>> {
        let mut out = trace.to_vec();
        for k in 0..count {
            let mut next = self.sample(out.last().map(|s| s.time));
            if k == 0
                && let (Some(gap), Some(last)) = (gap_us, out.last())
            {
                next.time = last.time.saturating_add(micros(gap));
            }
            out.push(next);
        }
        out
    }
}

/// Whether no proposition occurs twice in `formula`.
pub fn is_read_once(formula: &F<GateState>) -> bool {
    fn walk(f: &F<GateState>, seen: &mut BTreeSet<String>) -> bool {
        match f {
            F::Atom(p) => seen.insert(p.name().to_owned()),
            F::Not(a)
            | F::Next(a)
            | F::WeakNext(a)
            | F::Always(a)
            | F::Eventually(a)
            | F::AlwaysWithin(_, a)
            | F::EventuallyWithin(_, a) => walk(a, seen),
            F::And(a, b) | F::Or(a, b) | F::Implies(a, b) | F::Until(a, b) | F::WeakUntil(a, b) => {
                walk(a, seen) && walk(b, seen)
            }
        }
    }
    walk(formula, &mut BTreeSet::new())
}

/// Whether the old engine's answer depends on samples not observed: the trace is empty, the answer changes when
/// the strong operators hold at the end instead of failing, or some extension changes it (64 random suffixes, then
/// every extension of one or two samples over all propositions and `GAPS_US`). Swift's draws, in Swift's order,
/// with Swift's early returns.
pub fn old_answer_depends_on_future(
    formula: &F<GateState>,
    trace: &[TraceSample<GateState>],
    rf: &mut RandomFormulas,
) -> bool {
    if trace.is_empty() {
        return true;
    }
    let old = legacy_answer(formula, trace);
    if evaluate(formula, 0, trace, true) != old {
        return true;
    }
    for _ in 0..64 {
        let gap = GAPS_US[rf.int(GAPS_US.len())];
        let count = 1 + rf.int(8);
        if legacy_answer(formula, &rf.extend(trace, count, Some(gap))) != old {
            return true;
        }
    }
    depends_on_short_extension(formula, trace, old, &[0.0])
}

/// Whether one of the extensions by one or two samples (every proposition, every `x` in `xs`, every gap) changes
/// `old`. Swift's gate uses `x = 0` only.
pub fn depends_on_short_extension(
    formula: &F<GateState>,
    trace: &[TraceSample<GateState>],
    old: bool,
    xs: &[f64],
) -> bool {
    let start = trace.last().map_or(VirtualTime::ZERO, |s| s.time);
    let mut suffixes: Vec<Vec<TraceSample<GateState>>> = vec![Vec::new()];
    for _ in 0..2 {
        let mut longer = Vec::new();
        for suffix in &suffixes {
            for bits in 0..8_u8 {
                for &x in xs {
                    for gap in GAPS_US {
                        let time = suffix
                            .last()
                            .map_or(start, |s| s.time)
                            .saturating_add(micros(gap));
                        let mut next = suffix.clone();
                        next.push(TraceSample::new(time, GateState { bits, x }));
                        longer.push(next);
                    }
                }
            }
        }
        let changes = longer.iter().any(|suffix| {
            let mut extended = trace.to_vec();
            extended.extend(suffix.iter().cloned());
            legacy_answer(formula, &extended) != old
        });
        if changes {
            return true;
        }
        suffixes = longer;
    }
    false
}
