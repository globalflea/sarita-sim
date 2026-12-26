// Copyright (c) 2026 the Sarita project authors

//! Each leaf library system with Swift's defaults, integrated by the solvers (through a single-leaf
//! `OdeProblem`) against its closed form or invariant, or evaluated against its algebraic equation.

mod common;

use common::leaf_problem::integrate_leaf;
use sarita_sim_dynamics::library::{
    Adder, Adder3D, Adder6D, MassSpringDamper, PredatorPrey, PyMassSpringDamper, ScalarAdder, SquareWave, VanDerPol,
    py_van_der_pol, python_adder, python_adder3d,
};
use sarita_sim_dynamics::system::{DEFAULT_MODULE, PYTHON_MODULE};
use sarita_sim_dynamics::{DynError, LeafSystem, Solver, math};

fn solvers() -> [Solver; 4] {
    [
        Solver::rk4(),
        Solver::cash_karp().with_tolerances(1e-12, 1e-9),
        Solver::dormand_prince5().with_tolerances(1e-12, 1e-9),
        Solver::dormand_prince5()
            .with_tolerances(1e-12, 1e-9)
            .with_dense_output(false),
    ]
}

/// Under-damped `m x'' + b x' + k x = 0`, `x(0) = 1`, `x'(0) = 0`.
fn msd_exact(m: f64, b: f64, k: f64, t: f64) -> f64 {
    let zeta = b / (2.0 * math::sqrt(m * k));
    let w0 = math::sqrt(k / m);
    let wd = w0 * math::sqrt(1.0 - zeta * zeta);
    math::exp(-zeta * w0 * t) * (math::cos(wd * t) + (zeta * w0 / wd) * math::sin(wd * t))
}

#[test]
fn mass_spring_dampers_follow_the_closed_form() -> Result<(), DynError> {
    for solver in solvers() {
        for python in [false, true] {
            let mut leaf = if python {
                LeafSystem::new(PyMassSpringDamper::build)
            } else {
                LeafSystem::new(MassSpringDamper::build)
            };
            let obs = integrate_leaf(&mut leaf, solver, 20.0, 0.05)?;
            let worst = obs
                .iter()
                .map(|(t, x)| (x[0] - msd_exact(100.0, 1.0, 50.0, *t)).abs())
                .fold(0.0, f64::max);
            // RK4 at dt = 0.05 over 20 s: ≈ 2e-7; the adaptive solvers at rel 1e-9: ≈ 1e-9.
            assert!(worst < 1e-6, "{} python={python}: {worst:e}", solver.name());
            assert_eq!(leaf.type_name(), "MassSpringDamper");
            assert_eq!(leaf.module_name(), if python { PYTHON_MODULE } else { DEFAULT_MODULE });
        }
    }
    // The output is the acceleration at the last evaluation; a zero mass gives 0.
    let mut leaf = LeafSystem::new(MassSpringDamper::build);
    let d = leaf.data_mut();
    d.states.set_scalar("x1", 0.5)?;
    d.states.set_scalar("x2", -0.25)?;
    d.inputs.set_scalar("f", 3.0)?;
    leaf.do_step(0.0)?;
    let want = (-50.0 * 0.5 - 1.0 * -0.25 + 3.0) / 100.0;
    assert_eq!(leaf.data().outputs.get_scalar("acceleration")?, want);
    assert_eq!(leaf.data().ders.get_scalar("dx2")?, want);
    assert_eq!(leaf.data().ders.get_scalar("dx1")?, -0.25);
    for mass in [0.0, f64::NAN, f64::INFINITY] {
        assert_eq!(MassSpringDamper::acceleration(mass, 1.0, 50.0, 3.0, 0.5, -0.25), 0.0);
    }
    Ok(())
}

#[test]
fn van_der_pol_without_damping_is_a_harmonic_oscillator() -> Result<(), DynError> {
    for solver in solvers() {
        for mut leaf in [LeafSystem::new(VanDerPol::build), LeafSystem::new(py_van_der_pol)] {
            leaf.data_mut().inputs.set_scalar("a", 0.0)?; // x' = −y, y' = x: x = cos t, y = sin t
            let obs = integrate_leaf(&mut leaf, solver, 10.0, 0.01)?;
            for (t, x) in &obs {
                let e = (x[0] - math::cos(*t)).abs().max((x[1] - math::sin(*t)).abs());
                assert!(e < 1e-7, "{} at {t}: {e:e}", solver.name());
            }
            assert_eq!(leaf.type_name(), "VanDerPol");
        }
    }
    // With damping (a = b = 1) the limit cycle has amplitude ≈ 2 (a classic property of the oscillator).
    let mut leaf = LeafSystem::new(VanDerPol::build);
    let obs = integrate_leaf(&mut leaf, Solver::rk4(), 60.0, 0.01)?;
    let late = obs
        .iter()
        .filter(|(t, _)| *t > 40.0)
        .map(|(_, x)| x[1].abs())
        .fold(0.0, f64::max);
    assert!((late - 2.0).abs() < 0.05, "limit cycle amplitude {late}");
    Ok(())
}

#[test]
fn predator_prey_conserves_its_invariant_and_takes_initial_inputs() -> Result<(), DynError> {
    // V = δx − γ ln x + βy − α ln y is constant along solutions of Lotka–Volterra.
    let invariant = |x: f64, y: f64| 1.0 * x - 3.0 * math::ln(x) + 1.0 * y - 1.5 * math::ln(y);
    for solver in solvers() {
        let mut leaf = LeafSystem::new(PredatorPrey::build);
        leaf.data_mut().inputs.set_scalar("x0", 2.0)?;
        leaf.pre_sim()?; // x0 changed: the state takes it; y keeps its default 2
        assert_eq!(leaf.data().states.get_scalar("x")?, 2.0);
        let v0 = invariant(2.0, 2.0);
        let obs = integrate_leaf(&mut leaf, solver, 10.0, 0.005)?;
        let drift = obs
            .iter()
            .map(|(_, x)| (invariant(x[0], x[1]) - v0).abs())
            .fold(0.0, f64::max);
        assert!(drift < 1e-6, "{}: invariant drift {drift:e}", solver.name());
    }
    // Swift's pre-sim rule: a state edited away from its default is kept while the input is at its default.
    let mut leaf = LeafSystem::new(PredatorPrey::build);
    leaf.data_mut().states.set_scalar("y", 5.0)?;
    leaf.pre_sim()?;
    assert_eq!(leaf.data().states.get_scalar("y")?, 5.0);
    Ok(())
}

#[test]
fn square_wave_follows_the_sign_of_the_sine() -> Result<(), DynError> {
    let mut leaf = LeafSystem::new(SquareWave::build);
    let d = leaf.data_mut();
    d.inputs.set_scalar("amplitude", 50.0)?;
    d.inputs.set_scalar("freq", 2.0)?;
    d.inputs.set_scalar("phaseRad", 0.5)?;
    for k in 0..200 {
        let t = f64::from(k) * 0.037;
        leaf.do_step(t)?;
        let want = if math::sin(t * 2.0 + 0.5) < 0.0 { 50.0 } else { 0.0 };
        assert_eq!(leaf.data().outputs.get_scalar("signal")?, want, "t = {t}");
    }
    // No states: every solver only samples it (the stateless RK4 fallback).
    let obs = integrate_leaf(&mut leaf, Solver::cash_karp(), 1.0, 0.25)?;
    assert_eq!(obs.iter().map(|o| o.0).collect::<Vec<_>>(), [0.0, 0.25, 0.5, 0.75, 1.0]);
    Ok(())
}

#[test]
fn adders_sum_in_swift_order() -> Result<(), DynError> {
    for mut leaf in [LeafSystem::new(Adder::build), LeafSystem::new(python_adder)] {
        leaf.data_mut().inputs.set_scalar("input1", 0.1)?;
        leaf.data_mut().inputs.set_scalar("input2", 0.2)?;
        leaf.do_step(0.0)?;
        assert_eq!(leaf.data().outputs.get_scalar("output1")?, 0.1 + 0.2);
    }
    for mut leaf in [LeafSystem::new(Adder3D::build), LeafSystem::new(python_adder3d)] {
        leaf.data_mut().inputs.set_vector("input1", &[1.0, 2.0, 3.0])?;
        leaf.data_mut().inputs.set_vector("input2", &[0.5, -2.0, 1e-17])?;
        leaf.do_step(0.0)?;
        assert_eq!(leaf.data().outputs.get_vector("output1")?, &[1.5, 0.0, 3.0 + 1e-17]);
        assert!(leaf.type_name().ends_with("Adder3D"));
    }
    let mut leaf = LeafSystem::new(Adder6D::build);
    let mut want = [0.0f64; 6];
    for k in 0..Adder6D::MAX_INPUTS {
        let v: Vec<f64> = (0..6).map(|i| 0.1 * (k * 6 + i) as f64).collect();
        leaf.data_mut().inputs.set_vector(format!("input_{k}").as_str(), &v)?;
        for (w, x) in want.iter_mut().zip(&v) {
            *w += x;
        }
    }
    leaf.do_step(0.0)?;
    assert_eq!(
        leaf.data().outputs.get_vector("out")?,
        &want,
        "bit-identical to the in-order loop"
    );
    let mut leaf = LeafSystem::new(ScalarAdder::build);
    let mut want = 0.0;
    for k in 0..ScalarAdder::MAX_INPUTS {
        leaf.data_mut()
            .inputs
            .set_scalar(format!("input_{k}").as_str(), 0.3 * k as f64)?;
        want += 0.3 * k as f64;
    }
    leaf.do_step(0.0)?;
    assert_eq!(leaf.data().outputs.get_scalar("out")?, want);
    // A vector input re-registered too short is an error, not a trap (Swift indexes past the end).
    leaf = LeafSystem::new(Adder3D::build);
    leaf.data_mut().inputs.register_vector("input2", 2, &[], "");
    assert!(matches!(leaf.do_step(0.0), Err(DynError::DimensionMismatch(_))));
    Ok(())
}
