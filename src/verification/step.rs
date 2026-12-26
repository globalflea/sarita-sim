// Copyright (c) 2026 the Sarita project authors

//! Step properties: conditions on two consecutive observations, with an explicit numerical tolerance.

use crate::observation::SimObservationPoint;
use crate::time::VirtualTime;
use std::fmt;
use std::sync::Arc;

/// What a step property sees of the step between two observations.
pub trait SimStep {
    /// The step's length in seconds (0 for two observations at the same time).
    fn seconds(&self) -> f64;
}

/// The step between two observations of a [`TraceMonitor`](super::TraceMonitor).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MonitorStep {
    /// Where the later observation was made.
    pub point: SimObservationPoint,
    /// The earlier observation's time.
    pub from: VirtualTime,
    /// The later observation's time.
    pub to: VirtualTime,
}

impl MonitorStep {
    /// The step from `from` to `to`, observed at `point`.
    #[must_use]
    pub fn new(point: SimObservationPoint, from: VirtualTime, to: VirtualTime) -> Self {
        Self { point, from, to }
    }
}

impl SimStep for MonitorStep {
    /// `to − from` in seconds (0 if `to` is earlier, which a monitor never passes).
    fn seconds(&self) -> f64 {
        (self.to - self.from).as_secs_f64()
    }
}

/// The error model of the solver that produced a step, for [`Tolerance::FromSolver`].
///
/// Swift's `.fromSolver` takes a `SimSolver`; the Rust solvers do not exist yet (step P5), so this carries the
/// two cases the tolerance distinguishes. The future solver type is expected to convert into it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SolverErrorModel {
    /// Fixed-step fourth-order Runge–Kutta (`rk4`): ε = `scale · h⁴`.
    FixedStepOrder4,
    /// An adaptive solver (`ck54`, `dp5`) with its per-step error targets: ε = `scale · (absolute + relative)`.
    Adaptive {
        /// Absolute error target.
        absolute_error: f64,
        /// Relative error target.
        relative_error: f64,
    },
}

/// The numerical slack ε a step property allows: never a bare constant.
#[derive(Debug, Clone, PartialEq)]
pub enum Tolerance {
    /// ε = 0: for discrete steps and exactly conserved quantities.
    Exact,
    /// A fixed ε with the reason it is right (the reason is required).
    Absolute {
        /// ε.
        epsilon: f64,
        /// Why this ε is right.
        reason: String,
    },
    /// ε from the solver (see [`SolverErrorModel`]); 0 for a step of length 0. `scale` carries the property's
    /// units and its sensitivity to state error, e.g. `2·E₀` for an energy quadratic in the states.
    FromSolver {
        /// The solver's error model.
        solver: SolverErrorModel,
        /// The property's scale.
        scale: f64,
    },
}

impl Tolerance {
    /// A fixed ε with the reason it is right.
    pub fn absolute(epsilon: f64, reason: impl Into<String>) -> Self {
        Self::Absolute {
            epsilon,
            reason: reason.into(),
        }
    }

    /// ε for a step of `seconds`.
    #[must_use]
    pub fn epsilon(&self, seconds: f64) -> f64 {
        match self {
            Self::Exact => 0.0,
            Self::Absolute { epsilon, .. } => *epsilon,
            Self::FromSolver { solver, scale } => {
                if seconds.is_nan() || seconds <= 0.0 {
                    return 0.0;
                }
                match solver {
                    SolverErrorModel::FixedStepOrder4 => scale * seconds.powf(4.0),
                    SolverErrorModel::Adaptive {
                        absolute_error,
                        relative_error,
                    } => scale * (absolute_error + relative_error),
                }
            }
        }
    }
}

type StepMargin<S, St> = Arc<dyn Fn(&S, &St, &S) -> f64 + Send + Sync>;

/// A property of a step `(s, step, s′)`: it holds when `margin(s, step, s′) + ε >= 0`, ε from the tolerance.
pub struct StepProperty<S, St> {
    name: String,
    unit: Option<String>,
    tolerance: Tolerance,
    margin: StepMargin<S, St>,
}

impl<S, St: SimStep> StepProperty<S, St> {
    /// A step property named `name` with margin `margin(before, step, after)`.
    pub fn new(
        name: impl Into<String>,
        tolerance: Tolerance,
        margin: impl Fn(&S, &St, &S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            unit: None,
            tolerance,
            margin: Arc::new(margin),
        }
    }

    /// `value(s′) <= value(s) + ε` (e.g. a passive system's energy), margin `value(s) − value(s′)`.
    pub fn non_increasing(
        name: impl Into<String>,
        tolerance: Tolerance,
        value: impl Fn(&S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, tolerance, move |before, _, after| {
            value(before) - value(after)
        })
    }

    /// The same property with a unit for its margin, e.g. `"J"`.
    #[must_use]
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// The property's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The unit of the margin, if it has one.
    #[must_use]
    pub fn unit(&self) -> Option<&str> {
        self.unit.as_deref()
    }

    /// The tolerance.
    #[must_use]
    pub fn tolerance(&self) -> &Tolerance {
        &self.tolerance
    }

    /// The margin without the tolerance.
    pub fn margin(&self, before: &S, step: &St, after: &S) -> f64 {
        (self.margin)(before, step, after)
    }

    /// The margin with the tolerance applied: holds iff `>= 0`.
    pub fn evaluate(&self, before: &S, step: &St, after: &S) -> f64 {
        self.margin(before, step, after) + self.tolerance.epsilon(step.seconds())
    }
}

impl<S, St> Clone for StepProperty<S, St> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            unit: self.unit.clone(),
            tolerance: self.tolerance.clone(),
            margin: Arc::clone(&self.margin),
        }
    }
}

impl<S, St> fmt::Debug for StepProperty<S, St> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StepProperty")
            .field("name", &self.name)
            .field("unit", &self.unit)
            .field("tolerance", &self.tolerance)
            .finish_non_exhaustive()
    }
}

impl<S, St> fmt::Display for StepProperty<S, St> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
