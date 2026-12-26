// Copyright (c) 2026 the Sarita project authors
//
// Derived from Boost.Numeric.Odeint (https://github.com/boostorg/odeint),
// Copyright 2010-2015 Karsten Ahnert, Mario Mulansky, Christoph Koke, BSL-1.0 (LICENSES/boost.txt).
// Changed: rewritten in Swift, and from Swift in Rust; guards against non-finite values and stalled steps added.

//! Integrators as functions over slices plus one trait, [`OdeProblem`], standing in for Swift's two closures
//! (`DerivativeFn`, `ObserverFn`). Every numeric expression keeps Swift's operand
//! order and parenthesisation (no `mul_add`, no iterator sums), so results can match Swift bit for bit on one
//! platform. Work buffers are reused: after the first call with a given state length nothing allocates.
//!
//! Solvers (Swift `SimSolverKind`): fixed-step RK4 ([`integrate_rk4`]), adaptive Cash–Karp 5(4)
//! ([`integrate_cash_karp54`]) and adaptive Dormand–Prince 5(4) with FSAL and optional dense output
//! ([`integrate_dopri5`]); [`Solver`] is the configuration and [`integrate`] dispatches on it.

mod ck54;
mod dense;
mod dopri5;
mod rk4;
mod solver;

use std::fmt;

use crate::math::{pow, swift_max, swift_min};

pub use ck54::{Ck54Work, attempt_cash_karp_step, integrate_cash_karp54};
pub use dense::{Dopri5Work, integrate_dopri5};
pub use dopri5::{Dopri5Step, attempt_dopri5_step, interpolate_dopri5};
pub use rk4::{Rk4Work, integrate_rk4, step_rk4};
pub use solver::{Solver, SolverKind, SolverWork, integrate};

/// What an observation asks the integrator to do next (Swift `ObserverVerdict`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Continue.
    Proceed,
    /// Continue, but `post_step` changed a value the derivative may depend on: drop cached stages.
    ProceedAfterModelChange,
    /// Stop now (a watcher fired).
    Halt,
}

/// Result of [`OdeProblem::observe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    /// What to do next.
    pub verdict: Verdict,
    /// Whether the observer rewrote `x` (post-step sync). Swift compares `x == preObs`, which is true without
    /// looking at the elements when `x` was not reassigned (same array buffer) and element-wise otherwise; the
    /// adaptive integrators compare only when this is set, which reproduces both cases, NaN included.
    pub rewrote_x: bool,
}

impl Observation {
    /// `Proceed` without rewriting `x`.
    pub const PROCEED: Self = Self {
        verdict: Verdict::Proceed,
        rewrote_x: false,
    };
}

/// One step attempt as an integrator decided it; passed to [`OdeProblem::on_attempt`] for tracing and fixtures.
#[derive(Clone, Copy, Debug)]
pub struct Attempt<'a> {
    /// Time at the start of the attempt.
    pub t: f64,
    /// Step size tried.
    pub h: f64,
    /// Proposed state at `t + h` (accepted or not).
    pub x_new: &'a [f64],
    /// Error ratio (0 for RK4).
    pub error_ratio: f64,
    /// Whether the controller accepted the step (including the forced acceptance at the minimum step).
    pub accepted: bool,
}

/// The problem an integrator solves: the model, borrowed mutably for the duration of one integration.
pub trait OdeProblem {
    /// Error the model can raise; the integrators return it unchanged.
    type Error;
    /// Evaluates the model at `(x, t)` and writes `dx/dt` into `dxdt` (same length as `x`).
    fn derivative(&mut self, x: &[f64], t: f64, dxdt: &mut [f64]) -> Result<(), Self::Error>;
    /// Observes a sample at `(x, t)`: post-step hooks, stores, watchers; may rewrite `x`.
    fn observe(&mut self, x: &mut [f64], t: f64) -> Result<Observation, Self::Error>;
    /// Called by the `integrate_*` functions after every step attempt, before the observation that may follow it.
    /// The default does nothing; Swift has no counterpart (tracing only, it must not change the model).
    fn on_attempt(&mut self, _attempt: &Attempt<'_>) {}
}

/// Absolute and relative error tolerances of the adaptive solvers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerances {
    /// Absolute tolerance (Swift `absErr`).
    pub abs: f64,
    /// Relative tolerance (Swift `relErr`).
    pub rel: f64,
}

/// Failures of the integrators themselves (the model's own errors pass through as `P::Error`).
#[derive(Clone, Debug, PartialEq)]
pub enum OdeError {
    /// `start`, `end` or `dt` is not finite, or `dt <= 0` (Swift checks this only in `simulate`).
    InvalidArgument(String),
    /// An accepted step did not advance time: `t + h == t` (Swift loops forever here).
    NoProgress {
        /// Time at which the integrator stalled.
        t: f64,
        /// Step size that no longer changes `t`.
        h: f64,
    },
}

impl fmt::Display for OdeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(m) => write!(f, "invalid integrator argument: {m}"),
            Self::NoProgress { t, h } => write!(f, "step size {h} no longer advances time {t}"),
        }
    }
}

impl std::error::Error for OdeError {}

/// Rejects arguments Swift's `simulate` rejects before calling an integrator.
pub(crate) fn check_span(start: f64, end: f64, dt: f64) -> Result<(), OdeError> {
    if start.is_finite() && end.is_finite() && dt.is_finite() && dt > 0.0 {
        Ok(())
    } else {
        Err(OdeError::InvalidArgument(format!(
            "start {start}, end {end} and dt {dt} must be finite and dt > 0"
        )))
    }
}

/// Step-size growth after an accepted step (Swift `acceptedStepFactor`).
pub fn accepted_step_factor(error_ratio: f64) -> f64 {
    if error_ratio == 0.0 {
        5.0
    } else {
        swift_max(1.0, swift_min(5.0, 0.9 * pow(error_ratio, -0.2)))
    }
}

/// Step-size shrink after a rejected step (Swift `rejectedStepFactor`).
pub fn rejected_step_factor(error_ratio: f64) -> f64 {
    if error_ratio.is_finite() {
        swift_max(0.2, 0.9 * pow(error_ratio, -0.25))
    } else {
        0.2
    }
}

/// Error ratio of one component (Swift `componentErrorRatio`).
pub fn component_error_ratio(err_val: f64, x_val: f64, hk1_val: f64, tol: Tolerances) -> f64 {
    let scale = tol.abs + tol.rel * (x_val.abs() + hk1_val.abs());
    if scale > 0.0 { err_val / scale } else { 0.0 }
}

/// Swift's acceptance test of the adaptive loops: a finite ratio `<= 1`, or the minimum step 1e-13 (forced).
pub fn accepts(error_ratio: f64, h: f64) -> bool {
    (error_ratio.is_finite() && error_ratio <= 1.0) || h <= 1e-13
}

/// Swift `maxErr = ratio.isNaN ? .nan : max(maxErr, ratio)`: a NaN ratio makes the maximum NaN, and since Swift's
/// `max(NaN, r)` is NaN, it stays NaN.
#[inline]
pub(crate) fn fold_ratio(max_err: f64, ratio: f64) -> f64 {
    if ratio.is_nan() {
        f64::NAN
    } else {
        swift_max(max_err, ratio)
    }
}

/// The step after an accepted one must still move time; `Err` instead of Swift's endless loop.
#[inline]
pub(crate) fn advance(t: f64, h: f64) -> Result<f64, OdeError> {
    let t_new = t + h;
    if t_new == t {
        Err(OdeError::NoProgress { t, h })
    } else {
        Ok(t_new)
    }
}

/// Resizes each buffer to `n` (allocates only when it grows past its capacity).
pub(crate) fn resize_all(bufs: &mut [&mut Vec<f64>], n: usize) {
    for b in bufs.iter_mut() {
        b.resize(n, 0.0);
    }
}

/// Element-wise `a == b` (Swift `[Double] ==` on different buffers; NaN is unequal).
pub(crate) fn same_values(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y)
}
