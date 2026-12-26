// Copyright (c) 2026 the Sarita project authors
//
// Derived from Boost.Numeric.Odeint (https://github.com/boostorg/odeint),
// Copyright 2010-2015 Karsten Ahnert, Mario Mulansky, Christoph Koke, BSL-1.0 (LICENSES/boost.txt).
// Changed: rewritten in Swift, and from Swift in Rust; guards against non-finite values and stalled steps added.

//! Classical fixed-step RK4 (Swift `stepRK4`, `integrateRK4`; `boost::numeric::odeint::runge_kutta4` with
//! `integrate_const`).

use super::{Attempt, Observation, OdeError, OdeProblem, Verdict, check_span, resize_all};
use crate::math::swift_max;

/// Reusable RK4 stage buffers; `out` holds the result of [`step_rk4`].
#[derive(Clone, Debug, Default)]
pub struct Rk4Work {
    k1: Vec<f64>,
    k2: Vec<f64>,
    k3: Vec<f64>,
    k4: Vec<f64>,
    xt: Vec<f64>,
    /// Result of the last step.
    pub out: Vec<f64>,
}

impl Rk4Work {
    fn resize(&mut self, n: usize) {
        let Self {
            k1,
            k2,
            k3,
            k4,
            xt,
            out,
        } = self;
        resize_all(&mut [k1, k2, k3, k4, xt, out], n);
    }
}

/// One classical RK4 step of size `h` from `(x, t)` into `w.out`.
pub fn step_rk4<P: OdeProblem>(p: &mut P, x: &[f64], t: f64, h: f64, w: &mut Rk4Work) -> Result<(), P::Error> {
    w.resize(x.len());
    p.derivative(x, t, &mut w.k1)?;
    for ((xt, &xi), &k) in w.xt.iter_mut().zip(x).zip(&w.k1) {
        *xt = xi + 0.5 * h * k;
    }
    p.derivative(&w.xt, t + 0.5 * h, &mut w.k2)?;
    for ((xt, &xi), &k) in w.xt.iter_mut().zip(x).zip(&w.k2) {
        *xt = xi + 0.5 * h * k;
    }
    p.derivative(&w.xt, t + 0.5 * h, &mut w.k3)?;
    for ((xt, &xi), &k) in w.xt.iter_mut().zip(x).zip(&w.k3) {
        *xt = xi + h * k;
    }
    p.derivative(&w.xt, t + h, &mut w.k4)?;
    let h6 = h / 6.0;
    let ks = w.k1.iter().zip(&w.k2).zip(&w.k3).zip(&w.k4);
    for ((o, &xi), (((&k1, &k2), &k3), &k4)) in w.out.iter_mut().zip(x).zip(ks) {
        *o = xi + h6 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
    }
    Ok(())
}

fn take_step<P: OdeProblem>(p: &mut P, x: &mut [f64], t: f64, h: f64, w: &mut Rk4Work) -> Result<(), P::Error> {
    step_rk4(p, x, t, h, w)?;
    x.copy_from_slice(&w.out);
    p.on_attempt(&Attempt {
        t,
        h,
        x_new: x,
        error_ratio: 0.0,
        accepted: true,
    });
    Ok(())
}

fn halted(o: Observation) -> bool {
    o.verdict == Verdict::Halt
}

/// Fixed-step RK4 over `[start, end]` with observations at `start + k·dt` and at `end`, with Swift's loop bound,
/// `start + step·dt` time formula and 1e-12
/// remainder rule. A system without states (`x` empty) is observed on the same grid without stepping.
pub fn integrate_rk4<P>(
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    dt: f64,
    w: &mut Rk4Work,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    check_span(start, end, dt)?;
    let step_dt = swift_max(dt, 1e-12);
    let n = x.len();
    let mut step: u64 = 0;
    let mut t = start;
    while t + step_dt <= end + 1e-13 {
        if halted(p.observe(x, t)?) {
            return Ok(());
        }
        if n > 0 {
            take_step(p, x, t, step_dt, w)?;
        }
        step += 1;
        t = start + step as f64 * step_dt;
    }
    if halted(p.observe(x, t)?) {
        return Ok(());
    }
    if end - t > 1e-12 {
        if n > 0 {
            take_step(p, x, t, end - t, w)?;
        }
        p.observe(x, end)?;
    }
    Ok(())
}
