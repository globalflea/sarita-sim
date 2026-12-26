// Copyright (c) 2026 the Sarita project authors
//
// Derived from Boost.Numeric.Odeint (https://github.com/boostorg/odeint),
// Copyright 2010-2015 Karsten Ahnert, Mario Mulansky, Christoph Koke, BSL-1.0 (LICENSES/boost.txt).
// Changed: rewritten in Swift, and from Swift in Rust; guards against non-finite values and stalled steps added.
//
// Derived from DOPRI5 (dopri5.f) by E. Hairer and G. Wanner (http://www.unige.ch/~hairer/software.html),
// Copyright (c) 2004, Ernst Hairer, BSD-2-Clause (LICENSES/hairer.txt).
// Changed: interpolate_dopri5 was rewritten from Fortran in Swift, and from Swift in Rust; the place is kept inside the step.

//! One Dormand–Prince 5(4) step with its FSAL stage and the continuous 4th-order interpolant (Swift
//! `attemptDopri5Step`, `interpolateDopri5`, `Dopri5StepResult`).

#![allow(clippy::needless_range_loop)] // the loops mirror Swift's `for i in 0..<n` statement by statement

use super::{OdeProblem, Tolerances, component_error_ratio, fold_ratio, resize_all};
use crate::math::{swift_max, swift_min};

/// Result of one Dormand–Prince attempt (Swift `Dopri5StepResult`): the proposal, the stages the interpolant needs,
/// FSAL `k7 = f(x_new, t + h)` and the error ratio. Reused across attempts; nothing allocates after the first.
#[derive(Clone, Debug, Default)]
pub struct Dopri5Step {
    /// Fifth-order solution at `t + h`.
    pub x_new: Vec<f64>,
    /// Stage 1 (the cached FSAL stage when one was passed in).
    pub k1: Vec<f64>,
    /// Stage 3.
    pub k3: Vec<f64>,
    /// Stage 4.
    pub k4: Vec<f64>,
    /// Stage 5.
    pub k5: Vec<f64>,
    /// Stage 6.
    pub k6: Vec<f64>,
    /// Stage 7, `f(x_new, t + h)`: the next step's `k1` (FSAL).
    pub k7: Vec<f64>,
    /// Maximum component error ratio (NaN if any component's is NaN).
    pub error_ratio: f64,
    k2: Vec<f64>,
    xt: Vec<f64>,
}

impl Dopri5Step {
    fn resize(&mut self, n: usize) {
        let Self {
            x_new,
            k1,
            k3,
            k4,
            k5,
            k6,
            k7,
            k2,
            xt,
            ..
        } = self;
        resize_all(&mut [x_new, k1, k3, k4, k5, k6, k7, k2, xt], n);
    }
}

/// One Dormand–Prince attempt of size `h` from `(x, t)` into `out` (Swift `attemptDopri5Step`). With `cached_k1`
/// (FSAL, the previous accepted step's `k7`) it takes six derivative evaluations, otherwise seven.
pub fn attempt_dopri5_step<P: OdeProblem>(
    p: &mut P,
    x: &[f64],
    t: f64,
    h: f64,
    tol: Tolerances,
    cached_k1: Option<&[f64]>,
    out: &mut Dopri5Step,
) -> Result<(), P::Error> {
    let n = x.len();
    out.resize(n);
    let Dopri5Step {
        x_new,
        k1,
        k3,
        k4,
        k5,
        k6,
        k7,
        error_ratio,
        k2,
        xt,
    } = out;
    match cached_k1 {
        // Without a cached first stage it is evaluated here
        Some(c) if c.len() == n => k1.copy_from_slice(c),
        _ => p.derivative(x, t, k1)?,
    }
    for i in 0..n {
        xt[i] = x[i] + h * (1.0 / 5.0) * k1[i];
    }
    p.derivative(xt, t + (1.0 / 5.0) * h, k2)?;
    for i in 0..n {
        xt[i] = x[i] + h * ((3.0 / 40.0) * k1[i] + (9.0 / 40.0) * k2[i]);
    }
    p.derivative(xt, t + (3.0 / 10.0) * h, k3)?;
    for i in 0..n {
        xt[i] = x[i] + h * ((44.0 / 45.0) * k1[i] - (56.0 / 15.0) * k2[i] + (32.0 / 9.0) * k3[i]);
    }
    p.derivative(xt, t + (4.0 / 5.0) * h, k4)?;
    for i in 0..n {
        xt[i] = x[i]
            + h * ((19372.0 / 6561.0) * k1[i] - (25360.0 / 2187.0) * k2[i] + (64448.0 / 6561.0) * k3[i]
                - (212.0 / 729.0) * k4[i]);
    }
    p.derivative(xt, t + (8.0 / 9.0) * h, k5)?;
    for i in 0..n {
        xt[i] = x[i]
            + h * ((9017.0 / 3168.0) * k1[i] - (355.0 / 33.0) * k2[i]
                + (46732.0 / 5247.0) * k3[i]
                + (49.0 / 176.0) * k4[i]
                - (5103.0 / 18656.0) * k5[i]);
    }
    p.derivative(xt, t + h, k6)?;
    for i in 0..n {
        x_new[i] = x[i]
            + h * ((35.0 / 384.0) * k1[i] + (500.0 / 1113.0) * k3[i] + (125.0 / 192.0) * k4[i]
                - (2187.0 / 6784.0) * k5[i]
                + (11.0 / 84.0) * k6[i]);
    }
    p.derivative(x_new, t + h, k7)?;

    let mut max_err = 0.0;
    let e1 = 35.0 / 384.0 - 5179.0 / 57600.0;
    let e3 = 500.0 / 1113.0 - 7571.0 / 16695.0;
    let e4 = 125.0 / 192.0 - 393.0 / 640.0;
    let e5 = -2187.0 / 6784.0 + 92097.0 / 339200.0;
    let e6 = 11.0 / 84.0 - 187.0 / 2100.0;
    let e7 = -1.0 / 40.0;
    for i in 0..n {
        let err_val = (h * (e1 * k1[i] + e3 * k3[i] + e4 * k4[i] + e5 * k5[i] + e6 * k6[i] + e7 * k7[i])).abs();
        let ratio = component_error_ratio(err_val, x[i], h * k1[i], tol);
        max_err = fold_ratio(max_err, ratio);
    }
    *error_ratio = max_err;
    Ok(())
}

/// Dense output: the state at `t_sample` inside the accepted step `(t_old, h, x_old) -> step`. `theta` is clamped to
/// `[0, 1]`; for `h <= 0` it
/// returns `x_old`. `out` must have the length of `x_old`.
pub fn interpolate_dopri5(t_sample: f64, t_old: f64, h: f64, x_old: &[f64], step: &Dopri5Step, out: &mut [f64]) {
    let s = step;
    let lens = [
        out.len(),
        s.x_new.len(),
        s.k1.len(),
        s.k3.len(),
        s.k4.len(),
        s.k5.len(),
        s.k6.len(),
        s.k7.len(),
    ];
    let n = lens.iter().fold(x_old.len(), |m, &l| m.min(l));
    let positive = h > 0.0;
    if !positive {
        out[..n].copy_from_slice(&x_old[..n]);
        return;
    }
    let theta = swift_max(0.0, swift_min(1.0, (t_sample - t_old) / h));
    let one_minus_theta = 1.0 - theta;
    let d1 = -12715105075.0 / 11282082432.0;
    let d3 = 87487479700.0 / 32700410799.0;
    let d4 = -10690763975.0 / 1880347072.0;
    let d5 = 701980252875.0 / 199316789632.0;
    let d6 = -1453857185.0 / 822651844.0;
    let d7 = 69997945.0 / 29380423.0;
    for i in 0..n {
        let r1 = s.x_new[i] - x_old[i];
        let r2 = h * s.k1[i] - r1;
        let r3 = r1 - h * s.k7[i] - r2;
        let r4 = h * (d1 * s.k1[i] + d3 * s.k3[i] + d4 * s.k4[i] + d5 * s.k5[i] + d6 * s.k6[i] + d7 * s.k7[i]);
        out[i] = x_old[i] + theta * (r1 + one_minus_theta * (r2 + theta * (r3 + one_minus_theta * r4)));
    }
}
