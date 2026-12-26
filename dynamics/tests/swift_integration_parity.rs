// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift tests that need only continuous leaves, stores and the
//! solvers, ported with Swift's expected values:
//! #8 `defaultAndRK4Integration`, #9 `dormandPrince5Integration`, #10 `dormandPrince5DenseTimeDiffAndRemainder`,
//! #11 `cashKarpAndConvergenceVerification`, #12 `simulationGetTime`,
//! #14 `multipleSimulationObjectDeterminism`, #2
//! `regressionBug01MatrixStateIntegration`.

mod common;

use common::live_systems::MatrixOdeSystem;
use sarita_sim_dynamics::library::{MassSpringDamper, PyMassSpringDamper, SquareWave, VanDerPol, py_van_der_pol};
use sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, math};

/// Swift `solveMSDAnalytically`: m = 100, k = 50, b = 1, x0 = 1.
fn solve_msd_analytically(time: &[f64]) -> Vec<f64> {
    let (mass, spring_k, damping, x0) = (100.0, 50.0, 1.0, 1.0);
    let zeta = damping / (2.0 * math::sqrt(mass * spring_k));
    let omega0 = math::sqrt(spring_k / mass);
    let omega_d = omega0 * math::sqrt(1.0 - zeta * zeta);
    let (a, b) = (x0, (zeta * omega0 * x0) / omega_d);
    time.iter()
        .map(|&t| math::exp(-zeta * omega0 * t) * (a * math::cos(omega_d * t) + b * math::sin(omega_d * t)))
        .collect()
}

fn msd(python: bool) -> LeafSystem {
    if python {
        LeafSystem::new(PyMassSpringDamper::build)
    } else {
        LeafSystem::new(MassSpringDamper::build)
    }
}

/// Swift `verifyMSDIntegration`.
fn verify_msd_integration(system: LeafSystem, solver: Solver, tolerance: f64) -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let s = sim.model_mut().insert_leaf(system);
    sim.model_mut().store(s, "x1")?;
    sim.model_mut().add_root(s, None)?;
    sim.simulate(50.0, 0.1, solver)?;
    let res = sim.model().results(s)?;
    let integrated = res.series("x1")?;
    let analytical = solve_msd_analytically(res.times());
    assert_eq!(integrated.len(), analytical.len());
    let max_error = integrated
        .iter()
        .zip(&analytical)
        .map(|(a, b)| (a - b).abs())
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(max_error < tolerance, "{}: max error {max_error}", solver.name());
    Ok(())
}

#[test]
fn default_and_rk4_integration() -> Result<(), DynError> {
    verify_msd_integration(msd(false), Solver::default(), 1e-5)?;
    verify_msd_integration(msd(false), Solver::rk4(), 1e-5)?;
    verify_msd_integration(msd(true), Solver::rk4(), 1e-5)
}

#[test]
fn dormand_prince5_integration() -> Result<(), DynError> {
    verify_msd_integration(msd(false), Solver::dormand_prince5(), 1e-3)?;
    verify_msd_integration(msd(true), Solver::dormand_prince5(), 1e-3)?;
    let high_acc = Solver {
        relative_error: 1e-6,
        ..Solver::dormand_prince5()
    };
    verify_msd_integration(msd(false), high_acc, 1e-5)?;
    verify_msd_integration(msd(true), high_acc, 1e-5)
}

#[test]
fn dormand_prince5_dense_time_diff_and_remainder() -> Result<(), DynError> {
    for python in [false, true] {
        let mut sim = Simulation::new();
        let s = sim.model_mut().insert_leaf(msd(python));
        sim.model_mut().store(s, "x1")?;
        sim.model_mut().add_root(s, None)?;
        sim.simulate(50.0, 0.1, Solver::dormand_prince5())?;
        let time = sim.model().results(s)?.times();
        assert_eq!(time.len(), 501);
        assert!(time.windows(2).all(|w| ((w[1] - w[0]) - 0.1).abs() < 1e-14));
    }
    // Non-multiple duration (0.25 with dt 0.1) and sub-step duration (0.05).
    for dur in [0.25, 0.05] {
        let mut sim = Simulation::new();
        let s = sim.model_mut().insert_leaf(msd(false));
        sim.model_mut().store(s, "x1")?;
        sim.model_mut().add_root(s, None)?;
        sim.simulate(dur, 0.1, Solver::dormand_prince5().with_tolerances(1e-10, 1e-8))?;
        assert!((sim.time() - dur).abs() < 1e-12);
        let exact = solve_msd_analytically(&[dur])[0];
        let x1 = sim.model().leaf(s)?.states.get_scalar("x1")?;
        assert!((x1 - exact).abs() < 1e-6, "dur {dur}: x1 {x1}, exact {exact}");
    }
    Ok(())
}

#[test]
fn cash_karp_and_convergence_verification() -> Result<(), DynError> {
    verify_msd_integration(msd(false), Solver::cash_karp(), 1e-2)?;
    verify_msd_integration(msd(true), Solver::cash_karp(), 1e-2)?;
    let high_acc = Solver {
        relative_error: 1e-8,
        ..Solver::cash_karp()
    };
    verify_msd_integration(msd(false), high_acc, 1e-7)?;
    verify_msd_integration(msd(true), high_acc, 1e-7)?;

    // Empirical O(h⁴) convergence of RK4: halving dt reduces the error by about 16.
    let x1_at_10 = |dt: f64| -> Result<f64, DynError> {
        let mut sim = Simulation::new();
        let s = sim.model_mut().insert_leaf(msd(false));
        sim.model_mut().add_root(s, None)?;
        sim.simulate(10.0, dt, Solver::rk4())?;
        sim.model().leaf(s)?.states.get_scalar("x1")
    };
    let exact10 = solve_msd_analytically(&[10.0])[0];
    let err_coarse = (x1_at_10(0.2)? - exact10).abs();
    let err_fine = (x1_at_10(0.1)? - exact10).abs();
    assert!(err_coarse / err_fine > 14.0, "ratio {}", err_coarse / err_fine);

    // Stateless CK54 observes t = 0 once.
    let mut sim = Simulation::new();
    let wave = sim.model_mut().insert_leaf(LeafSystem::new(SquareWave::build));
    sim.model_mut().store(wave, "signal")?;
    sim.model_mut().add_root(wave, None)?;
    sim.simulate(1.0, 0.5, Solver::cash_karp())?;
    assert_eq!(sim.model().results(wave)?.times(), &[0.0, 0.5, 1.0]);
    Ok(())
}

#[test]
fn simulation_get_time() -> Result<(), DynError> {
    for build in [LeafSystem::new(VanDerPol::build), LeafSystem::new(py_van_der_pol)] {
        let mut sim = Simulation::new();
        let s = sim.model_mut().insert_leaf(build);
        sim.model_mut().add_root(s, None)?;
        assert_eq!(sim.time(), 0.0);
        sim.simulate(2.0, 0.1, Solver::default())?;
        assert!((sim.time() - 2.0).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn multiple_simulation_object_determinism() -> Result<(), DynError> {
    let run = || -> Result<Vec<u64>, DynError> {
        let mut sim = Simulation::new();
        let s = sim.model_mut().insert_leaf(msd(false));
        sim.model_mut().store(s, "x1")?;
        let d = sim.model_mut().leaf_mut(s)?;
        d.inputs.set_scalar("b", 50.0)?;
        d.inputs.set_scalar("f", 0.0)?;
        sim.model_mut().add_root(s, None)?;
        sim.simulate(5.0, 0.1, Solver::default())?;
        Ok(sim
            .model()
            .results(s)?
            .series("x1")?
            .iter()
            .map(|v| v.to_bits())
            .collect())
    };
    let x_ref = run()?;
    assert_eq!(x_ref.len(), 51);
    for _ in 0..60 {
        assert_eq!(run()?, x_ref, "compared as bits, not with ==");
    }
    Ok(())
}

#[test]
fn regression_bug01_matrix_state_integration() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let s = sim.model_mut().insert_leaf(LeafSystem::new(MatrixOdeSystem::build));
    sim.model_mut().add_root(s, None)?;
    sim.simulate(1.0, 0.1, Solver::default())?;
    let mat = sim.model().leaf(s)?.states.matrix_rows("M")?;
    for (got, want) in mat.concat().iter().zip([1.0, 2.0, 3.0, 4.0]) {
        assert!((got - want).abs() < 1e-12, "{got} vs {want}");
    }
    Ok(())
}
