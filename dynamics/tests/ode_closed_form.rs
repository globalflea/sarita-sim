// Copyright (c) 2026 the Sarita project authors

//! Every solver against closed-form solutions, and the observed order of convergence of each method from
//! step halving. Tolerances are stated per case; no Swift numbers are used (none were recorded for these problems).

mod common;

use common::problems::{Recorder, Rhs, max_abs_diff};
use sarita_sim_dynamics::ode::{
    Ck54Work, Dopri5Step, Rk4Work, SolverWork, attempt_cash_karp_step, attempt_dopri5_step, integrate, step_rk4,
};
use sarita_sim_dynamics::{DynError, Solver, Tolerances};

fn run(rhs: Rhs, x0: &[f64], end: f64, dt: f64, solver: Solver) -> Result<(Vec<f64>, Recorder), DynError> {
    let mut p = Recorder::new(rhs);
    let mut x = x0.to_vec();
    integrate(&solver, &mut p, &mut x, 0.0, end, dt, &mut SolverWork::default())?;
    Ok((x, p))
}

/// Worst error over every observation and at the end (dense `dp5` ends in the state at `end`).
fn worst(rhs: Rhs, x0: &[f64], end: f64, dt: f64, solver: Solver) -> Result<f64, DynError> {
    let (x, p) = run(rhs, x0, end, dt, solver)?;
    let mut e = max_abs_diff(&x, &rhs.exact(x0, end));
    for (t, xo) in &p.observed {
        e = e.max(max_abs_diff(xo, &rhs.exact(x0, *t)));
    }
    Ok(e)
}

fn solvers() -> [(Solver, &'static str); 4] {
    let tight = |s: Solver| s.with_tolerances(1e-12, 1e-9);
    [
        (Solver::rk4(), "rk4"),
        (tight(Solver::cash_karp()), "ck54"),
        (tight(Solver::dormand_prince5()), "dp5 dense"),
        (tight(Solver::dormand_prince5().with_dense_output(false)), "dp5"),
    ]
}

#[test]
fn exponential_decay_every_solver() -> Result<(), DynError> {
    // RK4 at dt = 0.01 over 5 s: global error ≈ C·dt⁴ ≈ 1e-10; adaptive solvers at rel 1e-9.
    for (solver, name) in solvers() {
        let e = worst(Rhs::Decay, &[1.0], 5.0, 0.01, solver)?;
        assert!(e < 1e-8, "{name}: max error {e}");
    }
    Ok(())
}

#[test]
fn harmonic_oscillator_every_solver() -> Result<(), DynError> {
    // ω = 2 over 10 s (about 3 periods): RK4 at dt = 0.01 has global error ≈ 1e-8.
    for (solver, name) in solvers() {
        let e = worst(Rhs::Harmonic, &[1.0, 0.0], 10.0, 0.01, solver)?;
        assert!(e < 1e-6, "{name}: max error {e}");
    }
    Ok(())
}

#[test]
fn stiffish_linear_system_every_solver() -> Result<(), DynError> {
    // Time constants 1 and 1/40. RK4 at dt = 0.01 has h·λ = 0.4 on the fast mode: local error ≈ 0.4⁵/120 ≈ 1e-4
    // in the first steps, so RK4 gets 2e-4; RK4 at dt = 0.001 gets 1e-7; the adaptive solvers at rel 1e-9 get 1e-6.
    for (solver, name) in solvers() {
        let e = worst(Rhs::Stiff, &[1.0, 1.0], 3.0, 0.01, solver)?;
        let tol = if name == "rk4" { 2e-4 } else { 1e-6 };
        assert!(e < tol, "{name}: max error {e}");
    }
    let e = worst(Rhs::Stiff, &[1.0, 1.0], 3.0, 0.001, Solver::rk4())?;
    assert!(e < 1e-7, "rk4 at dt = 0.001: max error {e}");
    Ok(())
}

#[test]
fn adaptive_solvers_grow_the_step_on_the_slow_mode() -> Result<(), DynError> {
    // After the fast mode (1/40 s) has decayed the controller grows h to several times the initial 0.01.
    for solver in [Solver::cash_karp(), Solver::dormand_prince5().with_dense_output(false)] {
        let (_, p) = run(Rhs::Stiff, &[1.0, 1.0], 5.0, 0.01, solver)?;
        let largest = p.attempts.iter().filter(|a| a.3).map(|a| a.1).fold(0.0, f64::max);
        assert!(largest > 0.05, "{}: largest accepted step {largest}", solver.name());
    }
    Ok(())
}

#[test]
fn dense_dp5_stops_at_end_and_ends_in_the_state_at_end() -> Result<(), DynError> {
    // A loop that kept stepping after the sample at `end` towards the next grid point would, with a step lying wholly
    // past `end`, interpolate at `end` with theta
    // clamped to 0, so `x` would be the state at that step's start. The loop stops once the samples are done and a
    // step has reached `end`: no attempt starts at or after `end`, and `x` is the state at `end`.
    let solver = Solver::dormand_prince5().with_tolerances(1e-12, 1e-9);
    for (end, dt, on_grid) in [(1.0, 0.1, true), (1.05, 0.1, false), (3.05, 0.7, false)] {
        let (x, p) = run(Rhs::Decay, &[1.0], end, dt, solver)?;
        assert!(
            p.attempts.iter().all(|a| a.0 < end),
            "end {end}: an attempt starts at or after end"
        );
        assert!(
            p.attempts.iter().any(|a| a.3 && a.0 + a.1 >= end),
            "end {end}: the last step reaches end"
        );
        let exact = Rhs::Decay.exact(&[1.0], end)[0];
        assert!(
            (x[0] - exact).abs() < 1e-9,
            "end {end}: x {} is the state at end ({exact})",
            x[0]
        );
        let (t_end, x_end) = p.observed.last().cloned().unwrap_or_default();
        assert_eq!(t_end, end);
        assert_eq!(
            x_end[0].to_bits(),
            x[0].to_bits(),
            "end {end}: the final state is the sample at end"
        );
        if on_grid {
            // The sample at `end` was observed in the loop, so the final call is the derivative at `end` with that
            // state; off the grid the final call is the observation at `end`.
            assert_eq!(p.calls.last().copied(), Some(end));
        }
    }
    Ok(())
}

/// Global error at t = 1 of the harmonic oscillator with `steps` fixed steps of one method.
fn fixed_step_error(method: &str, steps: u32) -> Result<f64, DynError> {
    let mut p = Recorder::new(Rhs::Harmonic);
    let mut x = vec![1.0, 0.0];
    let h = 1.0 / f64::from(steps);
    let tol = Tolerances { abs: 0.0, rel: 0.0 };
    let (mut rk4, mut ck, mut dp) = (Rk4Work::default(), Ck54Work::default(), Dopri5Step::default());
    for k in 0..steps {
        let t = f64::from(k) * h;
        match method {
            "rk4" => {
                step_rk4(&mut p, &x, t, h, &mut rk4)?;
                x.copy_from_slice(&rk4.out);
            }
            "ck54" => {
                attempt_cash_karp_step(&mut p, &x, t, h, tol, &mut ck)?;
                x.copy_from_slice(&ck.x_new);
            }
            _ => {
                attempt_dopri5_step(&mut p, &x, t, h, tol, None, &mut dp)?;
                x.copy_from_slice(&dp.x_new);
            }
        }
    }
    Ok(max_abs_diff(&x, &Rhs::Harmonic.exact(&[1.0, 0.0], 1.0)))
}

#[test]
fn observed_order_of_convergence_per_method() -> Result<(), DynError> {
    // Halving h divides the global error by 2^p; RK4 is order 4, both embedded pairs propagate order 5.
    for (method, order) in [("rk4", 4.0), ("ck54", 5.0), ("dp5", 5.0)] {
        let coarse = fixed_step_error(method, 10)?;
        let fine = fixed_step_error(method, 20)?;
        let finer = fixed_step_error(method, 40)?;
        for (a, b) in [(coarse, fine), (fine, finer)] {
            let observed = (a / b).log2();
            assert!(
                (observed - order).abs() < 0.3,
                "{method}: observed order {observed}, errors {a:e} {b:e}"
            );
        }
    }
    Ok(())
}

#[test]
fn rk4_global_error_ratio_from_halving_dt_through_the_driver() -> Result<(), DynError> {
    // The same check as Swift's MSD convergence test, on the oscillator: coarse/fine > 14 (2⁴ = 16).
    let coarse = run(Rhs::Harmonic, &[1.0, 0.0], 10.0, 0.2, Solver::rk4())?.0;
    let fine = run(Rhs::Harmonic, &[1.0, 0.0], 10.0, 0.1, Solver::rk4())?.0;
    let exact = Rhs::Harmonic.exact(&[1.0, 0.0], 10.0);
    let ratio = max_abs_diff(&coarse, &exact) / max_abs_diff(&fine, &exact);
    assert!(ratio > 14.0, "ratio {ratio}");
    Ok(())
}

#[test]
fn tighter_tolerance_gives_smaller_error() -> Result<(), DynError> {
    for kind in [Solver::cash_karp(), Solver::dormand_prince5()] {
        let loose = worst(Rhs::Harmonic, &[1.0, 0.0], 10.0, 0.1, kind.with_tolerances(1e-10, 1e-4))?;
        let tight = worst(
            Rhs::Harmonic,
            &[1.0, 0.0],
            10.0,
            0.1,
            kind.with_tolerances(1e-14, 1e-10),
        )?;
        assert!(tight < loose / 100.0, "{}: {loose:e} vs {tight:e}", kind.name());
        assert!(tight < 1e-8, "{}: {tight:e}", kind.name());
    }
    Ok(())
}
