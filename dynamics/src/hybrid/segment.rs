// Copyright (c) 2026 the Sarita project authors

//! One segment of a horizon. RK4 (and any model
//! without states) takes one step per segment; Cash–Karp and Dormand–Prince take adaptive steps clipped to the
//! segment end, only full steps adapting the step size. After each accepted step `crossing.rs` looks for a watcher
//! crossing. A step budget can suspend the segment between two steps; the position is kept in the [`Horizon`].

use super::crossing::{Checked, Probe, Search, detect_crossing};
use super::{Horizon, HybridStepper, HybridWork, StateCrossing};
use crate::error::DynError;
use crate::math::{swift_max, ulp};
use crate::model::SystemId;
use crate::ode::{
    SolverKind, accepted_step_factor, attempt_cash_karp_step, attempt_dopri5_step, rejected_step_factor, step_rk4,
};
use crate::sim::problem::ModelProblem;

/// How a segment ended.
pub(crate) enum Segment {
    Finished,
    Crossing(StateCrossing),
    /// The step budget ran out before a step; integration time reached.
    Suspended(f64),
}

/// The step budget of one `advance_horizon` call: `None` is unlimited.
pub(crate) struct Budget(pub(crate) Option<u64>);

impl Budget {
    /// Takes one step from the budget; `false` when none is left (checked before every step attempt).
    fn take(&mut self) -> bool {
        match &mut self.0 {
            None => true,
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
        }
    }
}

/// A segment `[t0, t1]` and the RK4 step to use for it (the grid interval on full intervals).
#[derive(Clone, Copy)]
pub(crate) struct Span {
    pub(crate) t0: f64,
    pub(crate) t1: f64,
    pub(crate) rk4_step: f64,
}

/// Swift `accepts`: a finite ratio `<= 1`, or the minimum step at `t` (forced).
fn accepts(error_ratio: f64, h: f64, t: f64) -> bool {
    (error_ratio.is_finite() && error_ratio <= 1.0) || h <= minimum_step(t)
}

/// The smallest step that still moves `t` (Swift `minimumStep`).
fn minimum_step(t: f64) -> f64 {
    swift_max(1e-13, 4.0 * ulp(t))
}

/// Swift `integrateSegment`, resumable after a suspension (`hz.t`).
pub(crate) fn integrate_segment(
    p: &mut ModelProblem<'_>,
    w: &mut HybridWork,
    hz: &mut Horizon,
    leaves: &[(String, SystemId)],
    span: Span,
    stepper: &mut HybridStepper,
    budget: &mut Budget,
) -> Result<Segment, DynError> {
    let HybridWork {
        rk4,
        rk4_probe,
        ck,
        ck_probe,
        step,
        interp,
        after,
        now,
        ..
    } = w;
    let (end_micros, grid) = (hz.end_micros, hz.grid);
    let Span { t0, t1, rk4_step } = span;
    if hz.x.is_empty() || stepper.solver.kind == SolverKind::Rk4 {
        if !budget.take() {
            return Ok(Segment::Suspended(t0));
        }
        let empty = hz.x.is_empty();
        if !empty {
            step_rk4(p, &hz.x, t0, rk4_step, rk4)?;
        }
        let x_new: &[f64] = if empty { &[] } else { &rk4.out };
        let checked = Checked {
            x_old: &hz.x,
            t_old: t0,
            x_new,
            t_new: t1,
            synced: false,
        };
        let search = Search {
            leaves,
            end_micros,
            grid,
            after,
            now,
        };
        let probe = Probe::Rk4 { t0, work: rk4_probe };
        if let Some(c) = detect_crossing(p, &mut hz.levels, checked, search, probe)? {
            return Ok(Segment::Crossing(c));
        }
        hz.x.copy_from_slice(x_new);
        return Ok(Segment::Finished);
    }
    let tol = stepper.solver.tolerances();
    let dp5 = stepper.solver.kind == SolverKind::Dp5;
    let mut t = hz.t.unwrap_or(t0);
    while t < t1 {
        if !budget.take() {
            hz.t = Some(t);
            return Ok(Segment::Suspended(t));
        }
        let clipped = t + stepper.h >= t1;
        let h = if clipped { t1 - t } else { stepper.h };
        let error_ratio = if dp5 {
            let cached = hz.has_cached_k1.then_some(hz.cached_k1.as_slice());
            attempt_dopri5_step(p, &hz.x, t, h, tol, cached, step)?;
            if accepts(step.error_ratio, h, t) {
                hz.cached_k1.clone_from(&step.k7);
                hz.has_cached_k1 = true;
            }
            step.error_ratio
        } else {
            attempt_cash_karp_step(p, &hz.x, t, h, tol, ck)?
        };
        if !accepts(error_ratio, h, t) {
            stepper.h = swift_max(minimum_step(t), h * rejected_step_factor(error_ratio)); // Swift: :125
            continue;
        }
        let t_new = if clipped { t1 } else { t + h };
        // Dp5's last evaluation was at `t + h`, which a clipped step can miss `t1` by an ulp.
        let synced = dp5 && !(hz.resync_clipped && clipped && t + h != t_new);
        let search = Search {
            leaves,
            end_micros,
            grid,
            after: &mut *after,
            now: &mut *now,
        };
        let (x_new, probe): (&[f64], Probe<'_>) = if dp5 {
            let probe = Probe::Dopri {
                t_old: t,
                h,
                step: &*step,
                out: &mut *interp,
            };
            (&step.x_new, probe)
        } else {
            let probe = Probe::CashKarp {
                t_old: t,
                tol,
                work: &mut *ck_probe,
            };
            (&ck.x_new, probe)
        };
        let checked = Checked {
            x_old: &hz.x,
            t_old: t,
            x_new,
            t_new,
            synced,
        };
        if let Some(c) = detect_crossing(p, &mut hz.levels, checked, search, probe)? {
            return Ok(Segment::Crossing(c));
        }
        hz.x.copy_from_slice(x_new);
        t = t_new;
        // A step clipped to the grid says nothing about the unclipped size, so only full steps adapt `h`.
        if !clipped && error_ratio.is_finite() && error_ratio < 0.5 {
            stepper.h = h * accepted_step_factor(error_ratio);
        }
    }
    hz.t = None;
    Ok(Segment::Finished)
}
