// Copyright (c) 2026 the Sarita project authors

//! Where the integrators observe (the sequence of times Swift's observer sees), FSAL derivative-call counts
//! and their invalidation, halting, the final evaluation of dense `dp5`, and
//! determinism (two runs bit-identical).

mod common;

use common::problems::{ObserverMode, Recorder, Rhs, bits};
use sarita_sim_dynamics::ode::{SolverWork, integrate};
use sarita_sim_dynamics::{DynError, Solver};

fn run(p: &mut Recorder, x0: &[f64], end: f64, dt: f64, s: Solver) -> Result<Vec<f64>, DynError> {
    let mut x = x0.to_vec();
    integrate(&s, p, &mut x, 0.0, end, dt, &mut SolverWork::default())?;
    Ok(x)
}

fn sparse() -> Solver {
    Solver::dormand_prince5().with_dense_output(false)
}

#[test]
fn rk4_observes_the_grid_then_the_remainder() -> Result<(), DynError> {
    let mut p = Recorder::new(Rhs::Decay);
    run(&mut p, &[1.0], 0.25, 0.1, Solver::rk4())?;
    // `start + k·dt` while `t + dt <= end + 1e-13`, then `t`, then `end` (Swift `integrateRK4`).
    assert_eq!(p.observed_times(), vec![0.0, 0.1, 2.0 * 0.1, 0.25]);
    assert_eq!(p.calls.len(), 3 * 4, "four evaluations per step");
    let mut p = Recorder::new(Rhs::Decay);
    run(&mut p, &[1.0], 0.3, 0.1, Solver::rk4())?;
    assert_eq!(p.observed_times(), vec![0.0, 0.1, 2.0 * 0.1, 3.0 * 0.1]);
    Ok(())
}

#[test]
fn stateless_adaptive_solvers_fall_back_to_rk4_and_observe_each_point_once() -> Result<(), DynError> {
    // Swift test `cashKarpAndConvergenceVerification`, last block: observations at [0, 0.5, 1.0].
    for s in [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5(), sparse()] {
        let mut p = Recorder::new(Rhs::Decay);
        run(&mut p, &[], 1.0, 0.5, s)?;
        assert_eq!(p.observed_times(), vec![0.0, 0.5, 1.0], "{}", s.name());
        assert!(p.calls.is_empty() && p.attempts.is_empty());
    }
    Ok(())
}

#[test]
fn adaptive_sparse_observes_start_and_every_accepted_step() -> Result<(), DynError> {
    for s in [Solver::cash_karp(), sparse()] {
        let mut p = Recorder::new(Rhs::Harmonic);
        run(&mut p, &[1.0, 0.0], 3.0, 0.1, s)?;
        let mut expected = vec![0.0];
        expected.extend(p.attempts.iter().filter(|a| a.3).map(|a| a.0 + a.1));
        assert_eq!(p.observed_times(), expected, "{}", s.name());
        assert_eq!(p.observed_times().last().copied(), Some(3.0));
    }
    Ok(())
}

#[test]
fn dense_dp5_observes_the_uniform_grid_and_the_remainder_end() -> Result<(), DynError> {
    for (end, grid) in [(1.0, 10u32), (0.25, 2), (0.05, 0)] {
        let mut p = Recorder::new(Rhs::Harmonic);
        run(&mut p, &[1.0, 0.0], end, 0.1, Solver::dormand_prince5())?;
        let mut expected: Vec<f64> = (0..=grid).map(|k| f64::from(k) * 0.1).collect();
        if end - expected.last().copied().unwrap_or(0.0) > 1e-12 {
            expected.push(end);
        }
        assert_eq!(p.observed_times(), expected, "end {end}");
        // Without a final observation the model is evaluated once more at `end`.
        let last_obs_calls = p.calls_at_observe.last().copied().unwrap_or(0);
        if expected.last() == Some(&(f64::from(grid) * 0.1)) && grid > 0 {
            assert_eq!(p.calls.last().copied(), Some(end));
            assert!(p.calls.len() > last_obs_calls);
        }
    }
    Ok(())
}

/// Derivative calls of a plain dp5 run: 7 per attempt until the first acceptance (no `k7` cached yet, a rejection
/// keeps the cache as it is), 6 for every later attempt (FSAL).
#[test]
fn fsal_reuses_k7_for_every_attempt_after_the_first() -> Result<(), DynError> {
    for s in [sparse(), Solver::dormand_prince5()] {
        let mut p = Recorder::new(Rhs::Harmonic);
        run(&mut p, &[1.0, 0.0], 5.0, 0.1, s.with_tolerances(1e-10, 1e-6))?;
        let attempts = p.attempts.len();
        let uncached = 1 + p.attempts.iter().position(|a| a.3).unwrap_or(attempts);
        assert!(uncached >= 2, "this case starts with a rejection");
        // Dense output ends on the grid point 5.0 here, so it evaluates once more at `end`.
        let extra = usize::from(s.dense_output);
        let mode = if s.dense_output { "dense" } else { "sparse" };
        assert_eq!(
            p.calls.len(),
            7 * uncached + 6 * (attempts - uncached) + extra,
            "{mode}: {attempts} attempts"
        );
    }
    let mut p = Recorder::new(Rhs::Harmonic);
    run(&mut p, &[1.0, 0.0], 5.0, 0.1, Solver::cash_karp())?;
    assert_eq!(p.calls.len(), 6 * p.attempts.len(), "ck54 has no FSAL");
    Ok(())
}

#[test]
fn model_change_or_rewritten_x_drops_fsal_identical_rewrite_keeps_it() -> Result<(), DynError> {
    let calls = |mode: ObserverMode| -> Result<(usize, usize), DynError> {
        let mut p = Recorder::new(Rhs::Decay).with_mode(mode);
        run(&mut p, &[1.0], 5.0, 0.1, sparse())?;
        Ok((p.calls.len(), p.attempts.len()))
    };
    let (plain, plain_attempts) = calls(ObserverMode::Plain)?;
    let (same, _) = calls(ObserverMode::RewriteSame)?;
    let (changed, changed_attempts) = calls(ObserverMode::ModelChange)?;
    let (nudged, nudged_attempts) = calls(ObserverMode::RewriteNudge)?;
    assert_eq!(same, plain, "an identical rewrite keeps k7 (Swift `x == preObs`)");
    assert_eq!(plain, 7 + 6 * (plain_attempts - 1));
    // Every attempt after an observation re-evaluates k1: 7 per attempt.
    assert_eq!(changed, 7 * changed_attempts);
    assert_eq!(nudged, 7 * nudged_attempts);
    Ok(())
}

#[test]
fn dense_restart_from_the_sample_after_a_model_change() -> Result<(), DynError> {
    let mut p = Recorder::new(Rhs::Decay).with_mode(ObserverMode::ModelChange);
    run(&mut p, &[1.0], 1.0, 0.1, Solver::dormand_prince5())?;
    let times = p.observed_times();
    assert_eq!(times, (0..=10).map(|k| f64::from(k) * 0.1).collect::<Vec<_>>());
    // After each sample the next attempt starts at the sample time and evaluates k1 afresh.
    for &t in &times[1..times.len() - 1] {
        assert!(p.attempts.iter().any(|a| a.0 == t), "an attempt restarts at {t}");
    }
    let mut q = Recorder::new(Rhs::Decay).with_mode(ObserverMode::RewriteNudge);
    run(
        &mut q,
        &[1.0],
        1.0,
        0.1,
        Solver::dormand_prince5().with_tolerances(1e-14, 1e-12),
    )?;
    // The sample at 1.0 (recorded before its own nudge) carries nine nudges of 1e-9, each decayed: ≈ 6e-9 above e⁻¹.
    let at_end = q.observed.last().map_or(f64::NAN, |o| o.1[0]);
    let excess = at_end - (-1.0f64).exp();
    assert!(excess > 1e-9 && excess < 1e-8, "excess {excess}");
    Ok(())
}

#[test]
fn halt_stops_at_the_first_halting_observation() -> Result<(), DynError> {
    for s in [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5(), sparse()] {
        let mut p = Recorder::new(Rhs::Ramp).with_mode(ObserverMode::HaltAt(0.3));
        let x = run(&mut p, &[0.0], 2.0, 0.1, s)?;
        let last = p.observed_times().last().copied().unwrap_or(f64::NAN);
        assert!(last >= 0.3 - 1e-12 && p.observed_times().iter().filter(|&&t| t >= 0.3 - 1e-12).count() == 1);
        assert!(
            (x[0] - last).abs() < 1e-12,
            "{}: x = {} at the halt time {last}",
            s.name(),
            x[0]
        );
    }
    Ok(())
}

/// Final state, observations `[t, x…]` and derivative-call times, all as bit patterns.
type Trace = (Vec<u64>, Vec<Vec<u64>>, Vec<u64>);

#[test]
fn two_runs_are_bit_identical() -> Result<(), DynError> {
    for s in [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5(), sparse()] {
        let once = || -> Result<Trace, DynError> {
            let mut p = Recorder::new(Rhs::Stiff);
            let x = run(&mut p, &[1.0, -0.5], 4.0, 0.1, s)?;
            let obs = p
                .observed
                .iter()
                .map(|(t, x)| [vec![t.to_bits()], bits(x)].concat())
                .collect();
            Ok((bits(&x), obs, bits(&p.calls)))
        };
        assert_eq!(once()?, once()?, "{}", s.name());
    }
    Ok(())
}
