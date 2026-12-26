// Copyright (c) 2026 the Sarita project authors

//! The zero-crossing search after each accepted step.
//! A crossing is a watcher going from false to true over the step; it is located by bisection over whole µs on the
//! step's own interpolant (DP5) or a fresh step from the step's start (RK4, CK54), and the model is left
//! synchronised at the first µs at which the watcher had crossed.

use super::grid::ceil_micros;
use super::{HybridGrid, StateCrossing};
use crate::error::DynError;
use crate::model::SystemId;
use crate::ode::{Ck54Work, Dopri5Step, Rk4Work, Tolerances, attempt_cash_karp_step, interpolate_dopri5, step_rk4};
use crate::sim::Simulation;
use crate::sim::problem::ModelProblem;

/// The state at a time inside the step being checked (Swift's `probe` closures).
pub(crate) enum Probe<'a> {
    /// A fresh RK4 step from the segment start.
    Rk4 { t0: f64, work: &'a mut Rk4Work },
    /// A fresh Cash–Karp attempt from the step start.
    CashKarp {
        t_old: f64,
        tol: Tolerances,
        work: &'a mut Ck54Work,
    },
    /// The accepted step's dense-output interpolant.
    Dopri {
        t_old: f64,
        h: f64,
        step: &'a Dopri5Step,
        out: &'a mut Vec<f64>,
    },
}

impl Probe<'_> {
    fn at(&mut self, p: &mut ModelProblem<'_>, x_old: &[f64], tp: f64) -> Result<&[f64], DynError> {
        match self {
            Self::Rk4 { t0, work } => {
                step_rk4(p, x_old, *t0, tp - *t0, work)?;
                Ok(&work.out)
            }
            Self::CashKarp { t_old, tol, work } => {
                attempt_cash_karp_step(p, x_old, *t_old, tp - *t_old, *tol, work)?;
                Ok(&work.x_new)
            }
            Self::Dopri { t_old, h, step, out } => {
                out.resize(x_old.len(), 0.0);
                interpolate_dopri5(tp, *t_old, *h, x_old, step, out);
                Ok(out)
            }
        }
    }
}

/// One accepted step to check.
pub(crate) struct Checked<'a> {
    pub(crate) x_old: &'a [f64],
    pub(crate) t_old: f64,
    pub(crate) x_new: &'a [f64],
    pub(crate) t_new: f64,
    /// The model was last evaluated at `(x_new, t_new)` (Swift's `synced`).
    pub(crate) synced: bool,
}

/// Where the search reads levels and how far it may go.
pub(crate) struct Search<'a> {
    pub(crate) leaves: &'a [(String, SystemId)],
    pub(crate) end_micros: i64,
    pub(crate) grid: HybridGrid,
    pub(crate) after: &'a mut Vec<bool>,
    pub(crate) now: &'a mut Vec<bool>,
}

/// Swift's `firstCrossed`: the first watcher false in `before` and true in `now`.
fn first_crossed(before: &[bool], now: &[bool]) -> Option<usize> {
    (0..now.len()).find(|&i| before.get(i) == Some(&false) && now[i])
}

fn arithmetic() -> DynError {
    DynError::InvalidConfiguration("crossing search overflows the µs range".to_string())
}

/// The earliest crossing in the step, if any watcher went from false to true over it.
pub(crate) fn detect_crossing(
    p: &mut ModelProblem<'_>,
    levels: &mut Vec<bool>,
    s: Checked<'_>,
    q: Search<'_>,
    mut probe: Probe<'_>,
) -> Result<Option<StateCrossing>, DynError> {
    if levels.is_empty() {
        return Ok(None);
    }
    if !s.synced {
        p.sync(s.x_new, s.t_new)?;
    }
    Simulation::read_levels(p.model, q.leaves, q.after)?;
    if first_crossed(levels, q.after).is_none() {
        levels.clone_from(q.after);
        return Ok(None);
    }
    let mut lo = ceil_micros(s.t_old)?.checked_sub(1).ok_or_else(arithmetic)?;
    let mut hi = ceil_micros(s.t_new)?.min(q.end_micros);
    while hi.checked_sub(lo).ok_or_else(arithmetic)? > 1 {
        let mid = lo + (hi - lo) / 2;
        let t_mid = mid as f64 / 1_000_000.0;
        let x = probe.at(p, s.x_old, t_mid)?;
        p.sync(x, t_mid)?;
        Simulation::read_levels(p.model, q.leaves, q.now)?;
        if first_crossed(levels, q.now).is_some() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let t_cross = q.grid.seconds(hi);
    let x = probe.at(p, s.x_old, t_cross)?;
    p.sync(x, t_cross)?;
    *p.time = t_cross;
    Simulation::read_levels(p.model, q.leaves, q.now)?;
    let mut index = first_crossed(levels, q.now)
        .or_else(|| first_crossed(levels, q.after))
        .unwrap_or(0);
    for (path, id) in q.leaves {
        let watchers = p.model.leaf(*id)?.watchers();
        if let Some((variable, threshold, is_greater)) = watchers.description(index) {
            return Ok(Some(StateCrossing {
                micros: hi,
                system_path: path.clone(),
                variable: variable.to_string(),
                threshold,
                is_greater,
            }));
        }
        index -= watchers.len();
    }
    Err(DynError::InvalidConfiguration(
        "Watcher set changed while integrating a horizon".to_string(),
    ))
}
