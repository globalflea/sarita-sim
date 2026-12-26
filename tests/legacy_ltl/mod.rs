// Copyright (c) 2026 the Sarita project authors

//! An independent, simple reference evaluator for the property-based gates: an earlier
//! `LTLEngine.evaluate`, generic over the state.
//!
//! Two-valued and recursive, straight from the definitions: an atom holds when its margin is `≥ 0` (so a NaN margin
//! is "false"), the end of the trace counts as false for `Next`, `Eventually`, `Until` and `EventuallyWithin`
//! (an unclosed `AlwaysWithin` as true), and nested operators cost O(n²) to O(n³). `WeakNext`, absent from the old
//! engine, holds past the last sample. `strong_end_holds` flips the end-of-trace convention of the strong operators
//! from false to true, to tell whether an answer hinges on samples nobody observed.
//!
//! It shares nothing with the production evaluator but the formula type and `SimProperty::margin`. Times are
//! compared in ticks (ns); Swift compares µs, and every trace of the gates is on whole µs, so the answers are the
//! same. `start + d` saturates instead of trapping on overflow (Swift's `Int64 +` traps; test-only code).

#![allow(dead_code)]

use sarita_sim::verification::{TemporalFormula as F, TraceSample};

/// Whether `formula` holds at sample `index` of `trace`, with the strong operators false (or, with
/// `strong_end_holds`, true) past the end.
pub fn evaluate<S>(
    formula: &F<S>,
    index: usize,
    trace: &[TraceSample<S>],
    strong_end_holds: bool,
) -> bool {
    if index >= trace.len() {
        return strong_end_holds;
    }
    let eval = |f: &F<S>, i: usize| evaluate(f, i, trace, strong_end_holds);
    let n = trace.len();
    match formula {
        F::Atom(property) => property.margin(&trace[index].state) >= 0.0,
        F::Not(phi) => !eval(phi, index),
        F::And(phi, psi) => eval(phi, index) && eval(psi, index),
        F::Or(phi, psi) => eval(phi, index) || eval(psi, index),
        F::Implies(phi, psi) => !eval(phi, index) || eval(psi, index),
        F::Next(phi) => {
            if index + 1 < n {
                eval(phi, index + 1)
            } else {
                strong_end_holds
            }
        }
        F::WeakNext(phi) => index + 1 >= n || eval(phi, index + 1),
        F::Always(phi) => (index..n).all(|j| eval(phi, j)),
        F::Eventually(phi) => strong_end_holds || (index..n).any(|j| eval(phi, j)),
        F::Until(phi, psi) => until(phi, psi, index, trace, strong_end_holds),
        F::WeakUntil(phi, psi) => {
            until(phi, psi, index, trace, strong_end_holds) || (index..n).all(|j| eval(phi, j))
        }
        F::EventuallyWithin(d, phi) => {
            let start = trace[index].time.ticks();
            let end = start.saturating_add(d.ticks());
            if strong_end_holds && end >= trace[n - 1].time.ticks() {
                return true;
            }
            (index..n).any(|j| in_window(trace[j].time.ticks(), start, end) && eval(phi, j))
        }
        F::AlwaysWithin(d, phi) => {
            let start = trace[index].time.ticks();
            let end = start.saturating_add(d.ticks());
            (index..n).all(|j| !in_window(trace[j].time.ticks(), start, end) || eval(phi, j))
        }
    }
}

/// Swift's `delta >= 0 && delta <= d`.
fn in_window(t: u64, start: u64, end: u64) -> bool {
    t >= start && t <= end
}

/// `phi U psi` at `index`: some `j` where `psi` holds with `phi` at every sample before it; past the end, the
/// convention, provided `phi` holds throughout.
fn until<S>(
    phi: &F<S>,
    psi: &F<S>,
    index: usize,
    trace: &[TraceSample<S>],
    strong_end_holds: bool,
) -> bool {
    let eval = |f: &F<S>, i: usize| evaluate(f, i, trace, strong_end_holds);
    for j in index..trace.len() {
        if eval(psi, j) && (index..j).all(|k| eval(phi, k)) {
            return true;
        }
    }
    strong_end_holds && (index..trace.len()).all(|k| eval(phi, k))
}

/// The old engine's two-valued answer at sample 0 (`true` on an empty trace, as it reported).
pub fn legacy_answer<S>(formula: &F<S>, trace: &[TraceSample<S>]) -> bool {
    trace.is_empty() || evaluate(formula, 0, trace, false)
}
