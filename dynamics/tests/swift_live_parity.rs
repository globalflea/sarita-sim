// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift `LiveBugRegressionTests`, ported with Swift's expected values:
//! #32 `postStepModelChangeInvalidatesFSAL` (8 cases), #33 `valueRevisionTracksChanges`, #34
//! `unchangedPostStepWritesKeepFSAL`. #31 `deadZoneHorizonTerminates` is in `swift_watcher_parity.rs`.
//! Model-private fields (`switchTime`, `doStepCalls`) are read by downcast.

mod common;

use common::live_systems::{PostStepWrite, SwitchedRateSystem, TaggingDecay};
use sarita_sim_dynamics::{BareSystem, DynError, LeafSystem, Simulation, Solver, math};

/// Swift `allSolvers`.
fn all_solvers() -> [Solver; 4] {
    [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5().with_dense_output(true),
        Solver::dormand_prince5().with_dense_output(false),
    ]
}

#[test]
fn post_step_model_change_invalidates_fsal() -> Result<(), DynError> {
    // Arguments `allSolvers × [.input, .parameter]`.
    for solver in all_solvers() {
        for to_parameter in [false, true] {
            let case = format!(
                "{} dense={} parameter={to_parameter}",
                solver.name(),
                solver.dense_output
            );
            let mut sim = Simulation::new();
            let sys = sim
                .model_mut()
                .insert_leaf(LeafSystem::new(|d| SwitchedRateSystem::build(to_parameter, d)));
            sim.model_mut().store(sys, "x")?;
            sim.model_mut().add_root(sys, None)?;
            sim.simulate(2.0, 0.1, solver)?;

            let m = sim.model();
            let behaviour = m.behaviour::<SwitchedRateSystem>(sys)?;
            let ts = behaviour
                .switch_time
                .ok_or_else(|| DynError::InvalidConfiguration(format!("{case}: no switch")))?;
            assert!(ts < 1.0, "{case}");
            let x = m.leaf(sys)?.states.get(behaviour.state());
            assert!((x - behaviour.exact_solution(2.0)).abs() <= 1e-9, "{case}: x(2) = {x}");
            let res = m.results(sys)?;
            for (&t, x) in res.times().iter().zip(res.series("x")?) {
                assert!((x - behaviour.exact_solution(t)).abs() <= 1e-9, "{case}: x({t}) = {x}");
            }
        }
    }
    Ok(())
}

#[test]
fn value_revision_tracks_changes() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let sys = m.insert_leaf(LeafSystem::new(|d| {
        d.input("u", 1.0, "No Description");
        d.pars.register_vector("g", &[1.0], "");
        BareSystem
    }));
    let composite = m.insert_composite();
    m.add_subsystem(composite, sys, "leaf")?;
    let (r0, c0) = (m.value_revision(sys)?, m.value_revision(composite)?);

    m.leaf_mut(sys)?.inputs.set_scalar("u", 1.0)?;
    m.leaf_mut(sys)?.pars.set_vector("g", &[1.0])?;
    assert_eq!(m.value_revision(sys)?, r0);
    assert_eq!(m.value_revision(composite)?, c0);

    m.leaf_mut(sys)?.inputs.set_scalar("u", 2.0)?;
    let r1 = m.value_revision(sys)?;
    assert_ne!(r1, r0);
    assert_ne!(m.value_revision(composite)?, c0);
    m.leaf_mut(sys)?.pars.set_vector("g", &[2.0])?;
    assert_ne!(m.value_revision(sys)?, r1);
    Ok(())
}

#[test]
fn unchanged_post_step_writes_keep_fsal() -> Result<(), DynError> {
    let derivative_evaluations = |write: PostStepWrite| -> Result<(usize, f64), DynError> {
        let mut sim = Simulation::new();
        let sys = sim
            .model_mut()
            .insert_leaf(LeafSystem::new(|d| TaggingDecay::build(write, d)));
        sim.model_mut().add_root(sys, None)?;
        sim.simulate(5.0, 0.1, Solver::dormand_prince5().with_dense_output(false))?;
        let calls = sim.model().behaviour::<TaggingDecay>(sys)?.do_step_calls;
        Ok((calls, sim.model().leaf(sys)?.states.get_scalar("x")?))
    };
    let untouched = derivative_evaluations(PostStepWrite::None)?;
    let rewritten = derivative_evaluations(PostStepWrite::SameValue)?;
    let changed = derivative_evaluations(PostStepWrite::NewValue)?;

    assert_eq!(rewritten.0, untouched.0);
    assert!(changed.0 > untouched.0);
    for run in [untouched, rewritten, changed] {
        assert_eq!(run.1, untouched.1);
        assert!((run.1 - math::exp(-5.0)).abs() <= 1e-5);
    }
    Ok(())
}
