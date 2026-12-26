// Copyright (c) 2026 the Sarita project authors
//
// Derived from Boost.Numeric.Odeint (https://github.com/boostorg/odeint),
// Copyright 2010-2015 Karsten Ahnert, Mario Mulansky, Christoph Koke, BSL-1.0 (LICENSES/boost.txt).
// Changed: rewritten in Swift, and from Swift in Rust; guards against non-finite values and stalled steps added.

//! Adaptive Cash–Karp 5(4) (Swift `attemptCashKarpStep`, `integrateCashKarp54`; `runge_kutta_cash_karp54` with
//! `integrate_adaptive`). Observations happen at `start` and after every accepted step only.

#![allow(clippy::needless_range_loop)] // the loops mirror Swift's `for i in 0..<n` statement by statement

use super::{
    Attempt, OdeError, OdeProblem, Rk4Work, Tolerances, Verdict, accepted_step_factor, accepts, advance, check_span,
    component_error_ratio, fold_ratio, integrate_rk4, rejected_step_factor, resize_all,
};
use crate::math::swift_max;

/// Reusable Cash–Karp buffers; `x_new` holds the proposal of the last [`attempt_cash_karp_step`].
#[derive(Clone, Debug, Default)]
pub struct Ck54Work {
    k: [Vec<f64>; 6],
    xt: Vec<f64>,
    /// Fifth-order solution of the last attempt.
    pub x_new: Vec<f64>,
}

impl Ck54Work {
    fn resize(&mut self, n: usize) {
        let [k1, k2, k3, k4, k5, k6] = &mut self.k;
        resize_all(&mut [k1, k2, k3, k4, k5, k6, &mut self.xt, &mut self.x_new], n);
    }
}

/// One Cash–Karp attempt of size `h` from `(x, t)`: the proposal goes to `w.x_new`, the error ratio is returned. Six
/// derivative evaluations.
pub fn attempt_cash_karp_step<P: OdeProblem>(
    p: &mut P,
    x: &[f64],
    t: f64,
    h: f64,
    tol: Tolerances,
    w: &mut Ck54Work,
) -> Result<f64, P::Error> {
    let n = x.len();
    w.resize(n);
    let [k1, k2, k3, k4, k5, k6] = &mut w.k;
    let xt = &mut w.xt;
    p.derivative(x, t, k1)?;
    for i in 0..n {
        xt[i] = x[i] + h * (1.0 / 5.0) * k1[i];
    }
    p.derivative(xt, t + (1.0 / 5.0) * h, k2)?;
    for i in 0..n {
        xt[i] = x[i] + h * ((3.0 / 40.0) * k1[i] + (9.0 / 40.0) * k2[i]);
    }
    p.derivative(xt, t + (3.0 / 10.0) * h, k3)?;
    for i in 0..n {
        xt[i] = x[i] + h * ((3.0 / 10.0) * k1[i] - (9.0 / 10.0) * k2[i] + (6.0 / 5.0) * k3[i]);
    }
    p.derivative(xt, t + (3.0 / 5.0) * h, k4)?;
    for i in 0..n {
        xt[i] =
            x[i] + h * ((-11.0 / 54.0) * k1[i] + (5.0 / 2.0) * k2[i] - (70.0 / 27.0) * k3[i] + (35.0 / 27.0) * k4[i]);
    }
    p.derivative(xt, t + h, k5)?;
    for i in 0..n {
        xt[i] = x[i]
            + h * ((1631.0 / 55296.0) * k1[i]
                + (175.0 / 512.0) * k2[i]
                + (575.0 / 13824.0) * k3[i]
                + (44275.0 / 110592.0) * k4[i]
                + (253.0 / 4096.0) * k5[i]);
    }
    p.derivative(xt, t + (7.0 / 8.0) * h, k6)?;

    let mut max_err = 0.0;
    let dc1 = 37.0 / 378.0 - 2825.0 / 27648.0;
    let dc3 = 250.0 / 621.0 - 18575.0 / 48384.0;
    let dc4 = 125.0 / 594.0 - 13525.0 / 55296.0;
    let dc5 = -277.0 / 14336.0;
    let dc6 = 512.0 / 1771.0 - 0.25;
    for i in 0..n {
        w.x_new[i] = x[i]
            + h * ((37.0 / 378.0) * k1[i]
                + (250.0 / 621.0) * k3[i]
                + (125.0 / 594.0) * k4[i]
                + (512.0 / 1771.0) * k6[i]);
        let err_val = (h * (dc1 * k1[i] + dc3 * k3[i] + dc4 * k4[i] + dc5 * k5[i] + dc6 * k6[i])).abs();
        let ratio = component_error_ratio(err_val, x[i], h * k1[i], tol);
        max_err = fold_ratio(max_err, ratio);
    }
    Ok(max_err)
}

/// Adaptive Cash–Karp over `[start, end]`, starting with step `initial_dt`. Without states it falls back to
/// [`integrate_rk4`] with `initial_dt`, as Swift.
/// A rejected step shrinks `h` down to 1e-13, where the step is accepted whatever its error (Swift's behaviour, kept
/// for parity); an accepted step that no longer moves `t` returns [`OdeError::NoProgress`].
pub fn integrate_cash_karp54<P>(
    p: &mut P,
    x: &mut [f64],
    start: f64,
    end: f64,
    initial_dt: f64,
    tol: Tolerances,
    w: &mut Ck54Work,
) -> Result<(), P::Error>
where
    P: OdeProblem,
    P::Error: From<OdeError>,
{
    if x.is_empty() {
        return integrate_rk4(p, x, start, end, initial_dt, &mut Rk4Work::default());
    }
    check_span(start, end, initial_dt)?;
    let mut t = start;
    let mut h = swift_max(initial_dt, 1e-9);
    if p.observe(x, t)?.verdict == Verdict::Halt {
        return Ok(());
    }
    while t < end - 1e-13 {
        if t + h > end {
            h = end - t;
        }
        let err = attempt_cash_karp_step(p, x, t, h, tol, w)?;
        let accepted = accepts(err, h);
        p.on_attempt(&Attempt {
            t,
            h,
            x_new: &w.x_new,
            error_ratio: err,
            accepted,
        });
        if accepted {
            t = advance(t, h)?;
            x.copy_from_slice(&w.x_new);
            if p.observe(x, t)?.verdict == Verdict::Halt {
                return Ok(());
            }
            if err.is_finite() && err < 0.5 {
                h *= accepted_step_factor(err);
            }
        } else {
            h = swift_max(1e-13, h * rejected_step_factor(err));
        }
    }
    Ok(())
}
