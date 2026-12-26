// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Solver configuration and the dispatch Swift's
//! `simulate` performs on it. With the `serde` feature both serialise in Swift's
//! `Codable` spelling (`{"kind":"dp5","absoluteError":1e-10,"relativeError":0.0001,"denseOutput":true}`).

use std::fmt;
use std::str::FromStr;

use super::{
    Ck54Work, Dopri5Work, OdeError, OdeProblem, Rk4Work, Tolerances, integrate_cash_karp54, integrate_dopri5,
    integrate_rk4,
};

/// The three solver algorithms of `pysim` (Swift `SimSolverKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum SolverKind {
    /// Classical fixed-step 4th-order Runge–Kutta (`"rk4"`).
    Rk4,
    /// Cash–Karp 5(4) adaptive (`"ck54"`).
    Ck54,
    /// Dormand–Prince 5(4) adaptive with optional dense output (`"dp5"`).
    Dp5,
}

impl SolverKind {
    /// Every kind, in Swift's declaration order (`CaseIterable`).
    pub const ALL: [Self; 3] = [Self::Rk4, Self::Ck54, Self::Dp5];

    /// Short name (`"rk4"`, `"ck54"`, `"dp5"`; Swift `rawValue`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Rk4 => "rk4",
            Self::Ck54 => "ck54",
            Self::Dp5 => "dp5",
        }
    }
}

impl fmt::Display for SolverKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for SolverKind {
    type Err = OdeError;
    fn from_str(s: &str) -> Result<Self, OdeError> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == s)
            .ok_or_else(|| OdeError::InvalidArgument(format!("unknown solver '{s}'")))
    }
}

/// Solver configuration (Swift `SimSolver`). Defaults are `pysim`'s: absolute 1e-10, relative 1e-4.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct Solver {
    /// Algorithm.
    pub kind: SolverKind,
    /// Absolute error tolerance of the adaptive solvers.
    pub absolute_error: f64,
    /// Relative error tolerance of the adaptive solvers.
    pub relative_error: f64,
    /// `dp5` only: observe on the uniform `dt` grid through the interpolant.
    pub dense_output: bool,
}

impl Solver {
    /// Swift `SimSolver.init(kind:)` with its defaults (1e-10, 1e-4, no dense output).
    pub fn new(kind: SolverKind) -> Self {
        Self {
            kind,
            absolute_error: 1e-10,
            relative_error: 1e-4,
            dense_output: false,
        }
    }

    /// Fixed-step RK4 (Swift `rungeKutta4()`: tolerances 0, no dense output). Swift's `simulate` default.
    pub fn rk4() -> Self {
        Self {
            kind: SolverKind::Rk4,
            absolute_error: 0.0,
            relative_error: 0.0,
            dense_output: false,
        }
    }

    /// Cash–Karp with `pysim`'s default tolerances (Swift `cashKarp()`).
    pub fn cash_karp() -> Self {
        Self::new(SolverKind::Ck54)
    }

    /// Dormand–Prince with `pysim`'s defaults and dense output on (Swift `dormandPrince5()`).
    pub fn dormand_prince5() -> Self {
        Self {
            dense_output: true,
            ..Self::new(SolverKind::Dp5)
        }
    }

    /// The same solver with other tolerances.
    pub fn with_tolerances(self, absolute_error: f64, relative_error: f64) -> Self {
        Self {
            absolute_error,
            relative_error,
            ..self
        }
    }

    /// The same solver with dense output on or off.
    pub fn with_dense_output(self, dense_output: bool) -> Self {
        Self { dense_output, ..self }
    }

    /// Short name (Swift `name`).
    pub fn name(&self) -> &'static str {
        self.kind.name()
    }

    /// The tolerances of the adaptive solvers.
    pub fn tolerances(&self) -> Tolerances {
        Tolerances {
            abs: self.absolute_error,
            rel: self.relative_error,
        }
    }
}

impl Default for Solver {
    /// RK4, Swift's `simulate(duration:dt:solver:)` default.
    fn default() -> Self {
        Self::rk4()
    }
}

/// Work buffers for every solver, kept by a caller that integrates repeatedly.
#[derive(Clone, Debug, Default)]
pub struct SolverWork {
    /// RK4 buffers.
    pub rk4: Rk4Work,
    /// Cash–Karp buffers.
    pub ck54: Ck54Work,
    /// Dormand–Prince buffers.
    pub dopri5: Dopri5Work,
}

/// Integrates `[start, end]` with `solver`, `dt` being RK4's step, the adaptive solvers' initial step and dense
/// output's sampling interval (Swift `simulate`'s `switch solver.kind`).
pub fn integrate<P>(
    solver: &Solver,
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    dt: f64,
    w: &mut SolverWork,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    let tol = solver.tolerances();
    match solver.kind {
        SolverKind::Rk4 => integrate_rk4(p, x, start, end, dt, &mut w.rk4),
        SolverKind::Ck54 => integrate_cash_karp54(p, x, start, end, dt, tol, &mut w.ck54),
        SolverKind::Dp5 => integrate_dopri5(p, x, start, end, dt, tol, solver.dense_output, &mut w.dopri5),
    }
}
