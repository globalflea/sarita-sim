// Copyright (c) 2026 the Sarita project authors

//! P5.0 spike gates: an analytic check, a determinism check, a snapshot/restore check, and the subclass pattern.
//! The model: a composite `drive` holding an `Adder` and a `MassSpringDamper`, with input ports `force` and `bias`
//! forwarded to the adder, the adder's sum connected to the spring's force, and the position forwarded to an
//! output port.

use sarita_sim_dynamics::library::{Adder, MassSpringDamper, SquareWave, python_adder};
use sarita_sim_dynamics::{DynError, LeafSystem, Model, Simulation, Solver, SystemId, math};

struct Drive {
    comp: SystemId,
    msd: SystemId,
}

fn drive(m: &mut Model) -> Result<Drive, DynError> {
    let comp = m.insert_composite();
    let adder = m.insert_leaf(LeafSystem::new(Adder::build));
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.add_subsystem(comp, adder, "adder")?;
    m.add_subsystem(comp, msd, "msd")?;
    m.connect(adder, "output1", msd, "f")?;
    m.add_input_port(comp, "force", "adder", "input1", "external force")?;
    m.add_input_port(comp, "bias", "adder", "input2", "constant force")?;
    m.add_output_port(comp, "position", "msd", "x1", "position")?;
    Ok(Drive { comp, msd })
}

/// `x(t)` of `m x'' + b x' + k x = F`, `x(0) = 1`, `x'(0) = 0`, under-damped (m = 100, b = 1, k = 50).
fn closed_form(t: f64, force: f64) -> f64 {
    let (m, k, b) = (100.0, 50.0, 1.0);
    let x_eq = force / k;
    let zeta = b / (2.0 * math::sqrt(m * k));
    let w0 = math::sqrt(k / m);
    let wd = w0 * math::sqrt(1.0 - zeta * zeta);
    let a = 1.0 - x_eq;
    x_eq + math::exp(-zeta * w0 * t) * (a * math::cos(wd * t) + (zeta * w0 * a / wd) * math::sin(wd * t))
}

#[test]
fn analytic_constant_force_through_ports() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let d = drive(m)?;
    m.add_root(d.comp, Some("drive"))?;
    m.set_mut(d.comp, sarita_sim_dynamics::SetKind::Inputs)?
        .set_scalar("force", 20.0)?;
    m.set_mut(d.comp, sarita_sim_dynamics::SetKind::Inputs)?
        .set_scalar("bias", 5.0)?;
    m.store(d.msd, "x1")?;
    m.store(d.comp, "position")?;
    sim.simulate(50.0, 0.1, Solver::rk4())?;

    let store = sim.model().results(d.msd)?;
    let x1 = store.series("x1")?;
    assert_eq!(x1.len(), 501);
    let worst = store
        .times()
        .iter()
        .zip(x1)
        .map(|(&t, &x)| (x - closed_form(t, 25.0)).abs())
        .fold(0.0, f64::max);
    // RK4 at dt = 0.1 on this spring: global error O(dt^4); Swift's MSD test allows 1e-5 for the unforced case.
    assert!(worst < 1e-5, "max error {worst}");
    // The forwarded output port carries the child's state at every sample, bit for bit.
    let position = sim.model().results(d.comp)?.series("position")?;
    assert!(position.iter().zip(x1).all(|(a, b)| a.to_bits() == b.to_bits()));
    Ok(())
}

/// Top level `[wave, drive]`: a square wave drives the composite's `force` port, so the run depends on time.
fn waved(sim: &mut Simulation) -> Result<Drive, DynError> {
    let m = sim.model_mut();
    let wave = m.insert_leaf(LeafSystem::new(SquareWave::build));
    m.leaf_mut(wave)?.inputs.set_scalar("amplitude", 30.0)?;
    m.leaf_mut(wave)?.inputs.set_scalar("freq", 2.0)?;
    m.add_root(wave, None)?;
    let d = drive(m)?;
    m.add_root(d.comp, Some("drive"))?;
    m.connect(wave, "signal", d.comp, "force")?;
    m.set_mut(d.comp, sarita_sim_dynamics::SetKind::Inputs)?
        .set_scalar("bias", 5.0)?;
    m.store(d.msd, "x1")?;
    Ok(d)
}

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn determinism_two_runs_bit_identical() -> Result<(), DynError> {
    let mut runs = Vec::new();
    for _ in 0..2 {
        let mut sim = Simulation::new();
        let d = waved(&mut sim)?;
        sim.simulate(2.0, 0.05, Solver::rk4())?;
        sim.simulate(3.0, 0.05, Solver::rk4())?;
        let store = sim.model().results(d.msd)?;
        runs.push((bits(store.times()), bits(store.series("x1")?), sim.snapshot()?));
    }
    assert_eq!(runs[0], runs[1]);
    Ok(())
}

#[test]
fn snapshot_restore_mid_run_continues_bit_identically() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let d = waved(&mut sim)?;
    sim.simulate(2.0, 0.05, Solver::rk4())?;
    let snap = sim.snapshot()?;
    let times_at_snap = bits(sim.model().results(d.msd)?.times());
    sim.simulate(3.0, 0.05, Solver::rk4())?;
    let store = sim.model().results(d.msd)?;
    let original = (bits(store.times()), bits(store.series("x1")?), sim.snapshot()?);

    sim.simulate(1.5, 0.05, Solver::rk4())?; // move further away before restoring
    sim.restore(&snap)?;
    assert_eq!(sim.time(), 2.0);
    assert_eq!(bits(sim.model().results(d.msd)?.times()), times_at_snap);
    assert_eq!(sim.snapshot()?, snap);

    sim.simulate(3.0, 0.05, Solver::rk4())?;
    let store = sim.model().results(d.msd)?;
    assert_eq!(
        (bits(store.times()), bits(store.series("x1")?), sim.snapshot()?),
        original
    );

    // A model with other systems is rejected, and nothing in it changes.
    let mut other = Simulation::new();
    let msd = other.model_mut().insert_leaf(LeafSystem::new(MassSpringDamper::build));
    other.model_mut().add_root(msd, Some("drive"))?;
    let before = other.snapshot()?;
    assert!(other.restore(&snap).is_err());
    assert_eq!(other.snapshot()?, before);
    Ok(())
}

#[test]
fn subclass_of_subclass_runs_base_behaviour_under_its_own_name() -> Result<(), DynError> {
    let mut leaf = LeafSystem::new(python_adder);
    assert_eq!(leaf.type_name(), "PythonAdder");
    leaf.data_mut().inputs.set_scalar("input1", 1.25)?;
    leaf.data_mut().inputs.set_scalar("input2", 2.5)?;
    leaf.do_step(0.0)?;
    assert_eq!(leaf.data().outputs.get_scalar("output1")?, 3.75);
    Ok(())
}
