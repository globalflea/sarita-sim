// Copyright (c) 2026 the Sarita project authors
//
// Derived from Boost.Numeric.Odeint (https://github.com/boostorg/odeint),
// Copyright 2010-2015 Karsten Ahnert, Mario Mulansky, Christoph Koke, BSL-1.0 (LICENSES/boost.txt).
// Changed: rewritten in Swift, and from Swift in Rust; guards against non-finite values and stalled steps added.

//! The Dormand–Prince 5(4) driver: adaptive
//! steps with FSAL reuse, either observed after every accepted step (`dense = false`, `integrate_adaptive`) or
//! observed on the uniform grid `start + k·dt` through the interpolant (`dense = true`, `integrate_const`), followed
//! by the remainder steps to `end` and a final evaluation at `end`. Dense mode stops
//! stepping once the samples are done and a step has reached `end`, so the final state is the state at
//! `end`.
//!
//! FSAL: Swift keeps `cachedK1: [Double]?`; here the last accepted step lives in `Dopri5Work::last`, whose `k7` is
//! the cache, and `has_cached` is the optional's flag. Accepting a step swaps the attempt buffer with `last`.

use std::mem::swap;

use super::{
    Attempt, Dopri5Step, Observation, OdeError, OdeProblem, Rk4Work, Tolerances, Verdict, accepted_step_factor,
    accepts, advance, attempt_dopri5_step, check_span, integrate_rk4, interpolate_dopri5, rejected_step_factor,
    resize_all, same_values,
};
use crate::math::swift_max;

/// Reusable Dormand–Prince buffers.
#[derive(Clone, Debug, Default)]
pub struct Dopri5Work {
    step: Dopri5Step,
    /// The last accepted step (Swift `lastAccepted.res`); its `k7` is the FSAL cache.
    last: Dopri5Step,
    last_x_old: Vec<f64>,
    last_t_old: f64,
    last_h: f64,
    has_last: bool,
    has_cached: bool,
    pre_obs: Vec<f64>,
    interp: Vec<f64>,
    scratch: Vec<f64>,
}

impl Dopri5Work {
    fn reset(&mut self, n: usize) {
        resize_all(
            &mut [
                &mut self.last_x_old,
                &mut self.pre_obs,
                &mut self.interp,
                &mut self.scratch,
            ],
            n,
        );
        self.has_last = false;
        self.has_cached = false;
    }

    fn attempt<P: OdeProblem>(
        &mut self,
        p: &mut P,
        x: &[f64],
        t: f64,
        h: f64,
        tol: Tolerances,
    ) -> Result<(), P::Error> {
        let cached = self.has_cached.then_some(self.last.k7.as_slice());
        attempt_dopri5_step(p, x, t, h, tol, cached, &mut self.step)
    }

    /// Swift `lastAccepted = (tOld, h, xOld, res)` and `cachedK1 = res.k7`; `x` becomes `x_new`.
    fn accept(&mut self, x: &mut [f64], t_old: f64, h: f64) {
        self.last_x_old.copy_from_slice(x);
        x.copy_from_slice(&self.step.x_new);
        swap(&mut self.step, &mut self.last);
        self.last_t_old = t_old;
        self.last_h = h;
        self.has_last = true;
        self.has_cached = true;
    }
}

fn report<P: OdeProblem>(p: &mut P, t: f64, h: f64, step: &Dopri5Step) -> bool {
    let accepted = accepts(step.error_ratio, h);
    p.on_attempt(&Attempt {
        t,
        h,
        x_new: &step.x_new,
        error_ratio: step.error_ratio,
        accepted,
    });
    accepted
}

fn adapt(h: f64, err: f64) -> f64 {
    if err.is_finite() && err < 0.5 {
        h * accepted_step_factor(err)
    } else {
        h
    }
}

fn shrink(h: f64, err: f64) -> f64 {
    swift_max(1e-13, h * rejected_step_factor(err))
}

/// Whether `x` or the model changed in the observer (Swift `x != preObs || verdict == .proceedAfterModelChange`).
fn changed(o: Observation, x: &[f64], pre_obs: &[f64]) -> bool {
    (o.rewrote_x && !same_values(x, pre_obs)) || o.verdict == Verdict::ProceedAfterModelChange
}

/// Adaptive Dormand–Prince over `[start, end]` from step `initial_dt` (Swift `integrateDormandPrince5`). Without
/// states it falls back to [`integrate_rk4`] with `initial_dt`, as Swift. An observer that rewrites `x` or reports a
/// model change drops the FSAL cache; in dense mode it also restarts from the sample.
#[allow(clippy::too_many_arguments)] // Swift's signature: problem, state, span, step, tolerances, mode, buffers
pub fn integrate_dopri5<P>(
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    initial_dt: f64,
    tol: Tolerances,
    dense: bool,
    w: &mut Dopri5Work,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    if x.is_empty() {
        return integrate_rk4(p, x, start, end, initial_dt, &mut Rk4Work::default());
    }
    check_span(start, end, initial_dt)?;
    w.reset(x.len());
    if dense {
        integrate_dense(p, x, start, end, initial_dt, tol, w)
    } else {
        integrate_sparse(p, x, start, end, initial_dt, tol, w)
    }
}

fn integrate_sparse<P>(
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    initial_dt: f64,
    tol: Tolerances,
    w: &mut Dopri5Work,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    let mut t = start;
    let mut h = swift_max(initial_dt, 1e-9);
    if p.observe(x, t)?.verdict == Verdict::Halt {
        return Ok(());
    }
    while t < end - 1e-13 {
        if t + h > end {
            h = end - t;
        }
        w.attempt(p, x, t, h, tol)?;
        let err = w.step.error_ratio;
        if report(p, t, h, &w.step) {
            let t_new = advance(t, h)?;
            w.accept(x, t, h);
            t = t_new;
            w.pre_obs.copy_from_slice(x);
            let o = p.observe(x, t)?;
            if o.verdict == Verdict::Halt {
                return Ok(());
            }
            // The cache is kept only if the observer proceeds and changed nothing.
            w.has_cached = o.verdict == Verdict::Proceed && !(o.rewrote_x && !same_values(x, &w.pre_obs));
            h = adapt(h, err);
        } else {
            h = shrink(h, err);
        }
    }
    Ok(())
}

fn integrate_dense<P>(
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    initial_dt: f64,
    tol: Tolerances,
    w: &mut Dopri5Work,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    let step_dt = swift_max(initial_dt, 1e-12);
    let mut t_cur = start;
    let mut h = swift_max(step_dt, 1e-9);
    let mut sample_index: u64 = 0;
    let mut sample_time = start;
    let mut last_observed = start;
    if p.observe(x, sample_time)?.verdict == Verdict::Halt {
        return Ok(());
    }
    sample_index += 1;
    sample_time = start + sample_index as f64 * step_dt;

    while sample_time <= end + 1e-13 {
        let progress = (sample_index, t_cur.to_bits());
        while t_cur < sample_time - 1e-13 {
            w.attempt(p, x, t_cur, h, tol)?;
            let err = w.step.error_ratio;
            if !report(p, t_cur, h, &w.step) {
                h = shrink(h, err);
                continue;
            }
            let t_old = t_cur;
            let t_new = advance(t_cur, h)?;
            w.accept(x, t_old, h);
            t_cur = t_new;
            while sample_time <= t_new + 1e-13 && sample_time <= end + 1e-13 {
                interpolate_dopri5(sample_time, t_old, h, &w.last_x_old, &w.last, &mut w.interp);
                w.pre_obs.copy_from_slice(&w.interp);
                let o = p.observe(&mut w.interp, sample_time)?;
                last_observed = sample_time;
                if o.verdict == Verdict::Halt {
                    x.copy_from_slice(&w.interp);
                    return Ok(());
                }
                sample_index += 1;
                let restart = changed(o, &w.interp, &w.pre_obs);
                if restart {
                    x.copy_from_slice(&w.interp);
                    t_cur = sample_time;
                    w.has_cached = false;
                    w.has_last = false;
                }
                sample_time = start + sample_index as f64 * step_dt;
                if restart {
                    break;
                }
            }
            h = adapt(h, err);
            if sample_time > end + 1e-13 && t_cur >= end - 1e-13 {
                // Every sample up to `end` is observed and the last step reaches `end`. Swift keeps
                // stepping towards the next grid point past `end`, so with two or
                // more such steps its final interpolation at `end` clamps theta to 0 in a step lying past `end`.
                break;
            }
        }
        if (sample_index, t_cur.to_bits()) == progress {
            // Swift loops forever here when `start + k·dt` stops moving
            return Err(OdeError::NoProgress { t: t_cur, h: step_dt }.into());
        }
    }

    while t_cur < end - 1e-13 {
        // The remainder, up to `end`
        if t_cur + h > end {
            h = end - t_cur;
        }
        w.attempt(p, x, t_cur, h, tol)?;
        let err = w.step.error_ratio;
        if report(p, t_cur, h, &w.step) {
            let t_new = advance(t_cur, h)?;
            w.accept(x, t_cur, h);
            t_cur = t_new;
            h = adapt(h, err);
        } else {
            h = shrink(h, err);
        }
    }

    if w.has_last {
        interpolate_dopri5(end, w.last_t_old, w.last_h, &w.last_x_old, &w.last, x);
    }
    if end - last_observed > 1e-12 {
        p.observe(x, end)?;
    } else {
        p.derivative(x, end, &mut w.scratch)?; // A final evaluation at `end`
    }
    Ok(())
}
