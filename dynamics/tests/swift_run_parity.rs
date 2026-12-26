// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The Swift tests that need the full run loop (discrete systems, pre-step hooks, discrete leaves inside a
//! composite), translated statement by statement, plus Rust checks of the run loop's seams: a
//! discrete system added mid-simulation, continued runs, and the final state of a dense `dp5` run.

mod common;

use common::step_systems::{PostStepTestSystem, PreStepTestSystem};
use common::systems::PostStepTestSystemCpp;
use sarita_sim_dynamics::library::{DiscretePID, LogisticMap, MassSpringDamper};
use sarita_sim_dynamics::{DynError, Dynamics, LeafData, LeafSystem, PortValue, SetKind, Simulation, Solver};

/// Swift `StalledDiscreteSystem`: discrete, first update at 0.5,
/// never reschedules itself; counts `preStep` calls.
struct StalledDiscreteSystem {
    pre_step_calls: u32,
}

impl Dynamics for StalledDiscreteSystem {
    fn type_name(&self) -> &str {
        "StalledDiscreteSystem"
    }
    fn pre_step(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.pre_step_calls += 1;
        Ok(())
    }
}

/// #5 Cfg `regressionBug07DiscreteSystemProgressGuard`.
#[test]
fn regression_bug07_discrete_system_progress_guard() -> Result<(), DynError> {
    let sys = LeafSystem::new(|d| {
        d.set_discrete(true);
        d.set_next_update(0.5);
        StalledDiscreteSystem { pre_step_calls: 0 }
    });
    let mut sim = Simulation::new();
    let s = sim.model_mut().insert_leaf(sys);
    sim.model_mut().add_root(s, None)?;
    sim.simulate(1.0, 0.5, Solver::rk4())?;
    let calls = sim.model().behaviour::<StalledDiscreteSystem>(s)?.pre_step_calls;
    assert!(calls > 0);
    assert!(sim.time() == 1.0);
    // The guard: 100 updates at 0.5, rescheduled to 1.0, 100 updates there, rescheduled to 1.5.
    assert_eq!(calls, 200);
    assert_eq!(sim.model().leaf(s)?.next_update(), 1.5);
    Ok(())
}

/// #13 Par `connectedDiscretePIDSystem`.
#[test]
fn connected_discrete_pid_system() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let sys = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.store(sys, "x1")?;
    m.leaf_mut(sys)?.inputs.set_scalar("b", 50.0)?;
    m.leaf_mut(sys)?.inputs.set_scalar("f", 0.0)?;
    m.add_root(sys, None)?;

    let controlsys = m.insert_leaf(LeafSystem::new(DiscretePID::build));
    let inputs = &mut m.leaf_mut(controlsys)?.inputs;
    inputs.set_scalar("refsig", 1.0)?;
    inputs.set_scalar("p", 1.0)?;
    inputs.set_scalar("plim", 400.0)?;
    inputs.set_scalar("i", 0.0)?;
    inputs.set_scalar("stepsize", 0.3)?;
    m.store(controlsys, "outsig")?;
    m.add_root(controlsys, None)?;

    m.connect(sys, "x1", controlsys, "insig")?;
    m.connect(sys, "x2", controlsys, "dsig")?;
    m.connect(controlsys, "outsig", sys, "f")?;
    m.leaf_mut(controlsys)?.inputs.set_scalar("d", 1.0)?;

    sim.simulate(5.0, 0.1, Solver::rk4())?;
    let pid_time = sim.model().results(controlsys)?.times();
    let msd_time = sim.model().results(sys)?.times();
    assert_eq!(pid_time.len(), 51);
    assert_eq!(msd_time.len(), 51);
    for i in 1..pid_time.len() {
        assert!(((pid_time[i] - pid_time[i - 1]) - 0.1).abs() < 1e-14);
        assert!(((msd_time[i] - msd_time[i - 1]) - 0.1).abs() < 1e-14);
    }
    Ok(())
}

/// #23 Cmp `preStepAndPostStepSuites`.
#[test]
fn pre_step_and_post_step_suites() -> Result<(), DynError> {
    let expected_cross = [-31.919999999999995, 54.71999999999999, -22.799999999999997];
    let derived = |sim: &Simulation, id, name: &str| -> Result<Vec<f64>, DynError> {
        Ok(sim.model().set(id, SetKind::Outputs)?.get_vector(name)?.to_vec())
    };
    for build in [PreStepTestSystem::python, PreStepTestSystem::cpp] {
        let mut sim = Simulation::new();
        let ps = sim.model_mut().insert_leaf(LeafSystem::try_new(build)?);
        sim.model_mut().add_root(ps, None)?;
        sim.simulate(1.0, 1.0, Solver::rk4())?;
        let d = derived(&sim, ps, "state_vector_derived")?;
        for i in 0..3 {
            assert!((d[i] - expected_cross[i]).abs() < 1e-12);
        }
    }

    // Composite preStep forwarding
    let mut sim_comp_pre = Simulation::new();
    let m = sim_comp_pre.model_mut();
    let comp_pre = m.insert_composite();
    let inner_pre = m.insert_leaf(LeafSystem::try_new(PreStepTestSystem::python)?);
    m.add_subsystem(comp_pre, inner_pre, "pre")?;
    let zero = [0.0; 3];
    m.expand_single_output(
        comp_pre,
        "derived",
        inner_pre,
        "state_vector_derived",
        PortValue::Vector(&zero),
    )?;
    m.add_root(comp_pre, None)?;
    sim_comp_pre.simulate(1.0, 1.0, Solver::rk4())?;
    let d = derived(&sim_comp_pre, comp_pre, "derived")?;
    for i in 0..3 {
        assert!((d[i] - expected_cross[i]).abs() < 1e-12);
    }

    let python = LeafSystem::try_new(PostStepTestSystem::build)?;
    for ps in [python, LeafSystem::new(PostStepTestSystemCpp::build)] {
        let mut sim = Simulation::new();
        let ps = sim.model_mut().insert_leaf(ps);
        sim.model_mut().add_root(ps, None)?;
        sim.simulate(2.0, 0.1, Solver::rk4())?;
        let states = &sim.model().leaf(ps)?.states;
        assert!(states.get_scalar("state_scalar")? == 1.23 * 2.0);
        assert!(states.get_vector("state_vector")? == [4.56 * 2.0, 4.56 * 2.0, 4.56 * 2.0]);
    }

    // Nested discrete subsystem inside a CompositeSystem executes on its discrete schedule
    let mut sim_comp_disc = Simulation::new();
    let m = sim_comp_disc.model_mut();
    let comp_disc = m.insert_composite();
    let lm = m.insert_leaf(LeafSystem::new(LogisticMap::build));
    m.leaf_mut(lm)?.inputs.set_scalar("r", 3.6)?;
    m.leaf_mut(lm)?.states.set_scalar("x", 0.5)?;
    m.store(lm, "x")?;
    m.add_subsystem(comp_disc, lm, "lm")?;
    m.add_root(comp_disc, None)?;
    sim_comp_disc.simulate(1.0, 0.1, Solver::rk4())?;
    assert!((sim_comp_disc.model().leaf(lm)?.states.get_scalar("x")? - 0.9).abs() < 1e-14);
    assert_eq!(sim_comp_disc.model().results(lm)?.series("x")?.len(), 11);
    Ok(())
}

/// Swift `runPreSimIfNeeded`: a discrete system added after the clock has moved, whose
/// schedule lies in the past, first updates at `now + max(next, 1e-9)`; a second run does not rerun its `pre_sim`.
#[test]
fn discrete_system_added_mid_simulation_is_rescheduled_from_now() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let plant = sim.model_mut().insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(plant, None)?;
    sim.simulate(2.5, 0.1, Solver::rk4())?;
    let lm = sim.model_mut().insert_leaf(LeafSystem::new(LogisticMap::build));
    sim.model_mut().leaf_mut(lm)?.states.set_scalar("x", 0.5)?;
    sim.model_mut().add_root(lm, None)?;
    sim.simulate(0.0, 0.1, Solver::rk4())?; // pre_sim only: next = 1.0 (stepsize) < 2.5, so 2.5 + 1.0
    assert_eq!(sim.model().leaf(lm)?.next_update(), 2.5 + 1.0);
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    let lm_data = sim.model().leaf(lm)?;
    assert_eq!(
        lm_data.states.get_scalar("x")?,
        2.0 * 0.5 * (1.0 - 0.5),
        "one update, at 3.5"
    );
    assert_eq!(lm_data.next_update(), 3.5 + 1.0);
    assert_eq!(sim.time(), 3.5);
    Ok(())
}

/// Through the run loop: after a dense `dp5` run the plant's state is its state at `end`, which is also
/// the last stored sample; a following run continues from there.
#[test]
fn dense_dp5_run_ends_in_the_state_at_end_and_continues_from_it() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.store(msd, "x1")?;
    m.add_root(msd, None)?;
    sim.simulate(10.0, 0.1, Solver::dormand_prince5())?;
    let x1 = sim.model().leaf(msd)?.states.get_scalar("x1")?;
    let r = sim.model().results(msd)?;
    assert_eq!(r.times().last().copied(), Some(sim.time()));
    assert_eq!(r.series("x1")?.last().map(|v| v.to_bits()), Some(x1.to_bits()));
    sim.simulate(1.0, 0.1, Solver::dormand_prince5())?;
    let r = sim.model().results(msd)?;
    assert_eq!(r.len(), 101 + 10, "the sample at 10 s is not stored twice");
    assert!((sim.time() - 11.0).abs() < 1e-12);
    Ok(())
}
