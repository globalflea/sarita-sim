// Copyright (c) 2026 the Sarita project authors

//! The adaptive controller's accept / reject / clamp paths, the minimum-step and no-progress paths, and the
//! controller factors, each hit and asserted against Swift's formulas.

mod common;

use common::problems::{Recorder, Rhs};
use sarita_sim_dynamics::ode::{
    SolverWork, accepted_step_factor, accepts, component_error_ratio, integrate, rejected_step_factor,
};
use sarita_sim_dynamics::{DynError, OdeError, Solver, Tolerances, math};

fn adaptive() -> [Solver; 3] {
    [
        Solver::cash_karp(),
        Solver::dormand_prince5().with_dense_output(false),
        Solver::dormand_prince5(),
    ]
}

fn run(p: &mut Recorder, x: &mut [f64], start: f64, end: f64, dt: f64, s: Solver) -> Result<(), DynError> {
    integrate(&s, p, x, start, end, dt, &mut SolverWork::default())
}

#[test]
fn controller_factors_follow_swift() {
    assert_eq!(accepted_step_factor(0.0), 5.0); // exact zero: maximum growth
    assert_eq!(accepted_step_factor(1e-12), 5.0); // clamped from above
    assert_eq!(accepted_step_factor(1.0), 1.0); // 0.9 clamped from below
    assert_eq!(accepted_step_factor(0.25), 0.9 * math::pow(0.25, -0.2));
    assert_eq!(rejected_step_factor(f64::NAN), 0.2);
    assert_eq!(rejected_step_factor(f64::INFINITY), 0.2);
    assert_eq!(rejected_step_factor(1e9), 0.2); // clamped from below
    assert_eq!(rejected_step_factor(2.0), 0.9 * math::pow(2.0, -0.25));
    let tol = Tolerances { abs: 1e-10, rel: 1e-4 };
    assert_eq!(
        component_error_ratio(1e-6, 2.0, -0.5, tol),
        1e-6 / (1e-10 + 1e-4 * (2.0 + 0.5))
    );
    assert_eq!(
        component_error_ratio(1.0, 0.0, 0.0, Tolerances { abs: 0.0, rel: 0.0 }),
        0.0
    );
    assert!(accepts(1.0, 0.1) && !accepts(1.0000001, 0.1) && !accepts(f64::NAN, 0.1));
    assert!(accepts(f64::NAN, 1e-13) && accepts(5.0, 1e-14)); // the forced minimum-step acceptance
}

#[test]
fn reject_then_accept_paths_and_step_size_updates() -> Result<(), DynError> {
    for s in adaptive() {
        let mut p = Recorder::new(Rhs::Harmonic);
        // A first step of 2 s is far too large at these tolerances: rejected, shrunk, retried.
        run(&mut p, &mut [1.0, 0.0], 0.0, 10.0, 2.0, s.with_tolerances(1e-10, 1e-6))?;
        let a = &p.attempts;
        assert!(!a[0].3, "{}: the first attempt is rejected", s.name());
        let (mut rejected, mut grown, mut kept) = (0, 0, 0);
        for w in a.windows(2) {
            let ((t0, h0, e0, acc0, _), (t1, h1, _, _, _)) = (&w[0], &w[1]);
            if !acc0 {
                rejected += 1;
                assert_eq!(*t1, *t0, "a rejected attempt is retried from the same time");
                assert_eq!(*h1, math::swift_max(1e-13, h0 * rejected_step_factor(*e0)));
                continue;
            }
            // Accepted: grow by Swift's factor below 0.5, keep h otherwise; or the next step is clipped to `end`.
            let expect = if *e0 < 0.5 { h0 * accepted_step_factor(*e0) } else { *h0 };
            assert!(
                *h1 == expect || *h1 == 10.0 - t1,
                "{} at t = {t1}: h {h1}, expected {expect}",
                s.name()
            );
            if *h1 == expect && *e0 < 0.5 {
                grown += 1;
            } else if *h1 == expect {
                kept += 1;
            }
        }
        assert!(
            rejected >= 1 && grown >= 1,
            "{}: {rejected} rejected, {grown} grown, {kept} kept",
            s.name()
        );
    }
    Ok(())
}

#[test]
fn constant_problem_grows_by_the_maximum_factor_and_clamps_to_end() -> Result<(), DynError> {
    for s in [Solver::cash_karp(), Solver::dormand_prince5().with_dense_output(false)] {
        let mut p = Recorder::new(Rhs::Constant);
        run(&mut p, &mut [3.0], 0.0, 1.0, 0.01, s)?;
        let hs: Vec<f64> = p.attempts.iter().map(|a| a.1).collect();
        // Error ratio exactly 0: h grows by 5 per step (0.01, 0.05, 0.25) until `t + h > end` clips it.
        assert_eq!(&hs[..3], &[0.01, 0.01 * 5.0, 0.01 * 5.0 * 5.0], "{}", s.name());
        let t_last = p.attempts.iter().map(|a| a.0).fold(0.0, f64::max);
        let last = p.attempts.last().map(|a| (a.0, a.1)).unwrap_or_default();
        assert_eq!(
            last,
            (t_last, 1.0 - t_last),
            "{}: the last step is clipped to end",
            s.name()
        );
        assert_eq!(p.observed.last().map(|o| o.0), Some(t_last + (1.0 - t_last)));
        assert!(p.attempts.iter().all(|a| a.2 == 0.0 && a.3));
    }
    Ok(())
}

#[test]
fn minimum_step_forces_acceptance_of_a_nan_step() -> Result<(), DynError> {
    for s in adaptive() {
        let mut p = Recorder::new(Rhs::NotANumber);
        let mut x = [1.0];
        run(&mut p, &mut x, 0.0, 1e-6, 1e-9, s)?;
        // h: 1e-9 · 0.2ᵏ until it reaches 1e-13, where the NaN-error step is accepted anyway (Swift parity).
        let first_accept = p.attempts.iter().position(|a| a.3).unwrap_or(usize::MAX);
        assert!(
            first_accept >= 5,
            "{}: accepted after {first_accept} rejections",
            s.name()
        );
        assert_eq!(p.attempts[first_accept].1, 1e-13);
        assert!(p.attempts[first_accept].2.is_nan());
        assert!(x[0].is_nan(), "{}: the forced step carries NaN into x", s.name());
    }
    Ok(())
}

#[test]
fn a_step_that_no_longer_moves_time_is_an_error_not_a_hang() {
    // At t = 1e6 the forced minimum step 1e-13 is below half an ulp, `t + h == t`; Swift loops forever.
    for s in adaptive() {
        let mut p = Recorder::new(Rhs::NotANumber);
        let r = run(&mut p, &mut [1.0], 1e6, 1e6 + 1.0, 0.1, s);
        assert!(
            matches!(r, Err(DynError::Integration(OdeError::NoProgress { t, h })) if t == 1e6 && h == 1e-13),
            "{}: {r:?}",
            s.name()
        );
    }
}

#[test]
fn invalid_spans_are_rejected_before_any_call() {
    for s in [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5()] {
        for (start, end, dt) in [
            (0.0, 1.0, f64::NAN),
            (0.0, 1.0, 0.0),
            (0.0, 1.0, -0.1),
            (0.0, f64::INFINITY, 0.1),
        ] {
            let mut p = Recorder::new(Rhs::Decay);
            let r = run(&mut p, &mut [1.0], start, end, dt, s);
            assert!(
                matches!(r, Err(DynError::Integration(OdeError::InvalidArgument(_)))),
                "{r:?}"
            );
            assert!(p.calls.is_empty() && p.observed.is_empty());
        }
    }
}

#[test]
fn derivative_error_stops_the_integration_with_that_error() {
    for s in [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
        Solver::dormand_prince5().with_dense_output(false),
    ] {
        let mut p = Recorder::new(Rhs::Decay);
        p.fail_after = Some(0.5);
        let r = run(&mut p, &mut [1.0], 0.0, 2.0, 0.1, s);
        match r {
            Err(DynError::InvalidConfiguration(m)) => assert!(m.starts_with("deliberate failure"), "{m}"),
            other => panic!("{}: {other:?}", s.name()),
        }
        let failing = p.calls.last().copied().unwrap_or(0.0);
        assert!(
            failing > 0.5 && p.observed.iter().all(|o| o.0 <= failing),
            "{}",
            s.name()
        );
    }
}
