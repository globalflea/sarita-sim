// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim's own tests, pysim/tests/ (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from Python to Swift, and from Swift to Rust; run by event handlers and scenario documents too.

//! Port of the Swift test `CompositeStoreAndStepTests.compositeSpringConnectionsAndStore` and its fixtures,
//! translated: each Swift constructor becomes `insert_*`, each composite subclass a
//! builder function, `addSystem`/`addSubsystem`/`addConnection`/ports/stores the same-named model calls in the same
//! statement order, and `try?` in a fixture becomes `?`. The expected values are Swift's.

use sarita_sim_dynamics::library::{MassSpringDamper, SquareWave};
use sarita_sim_dynamics::{DynError, LeafSystem, Model, SetKind, Simulation, Solver, SystemId};

const X1_AT_2S: f64 = 0.3240587706226495;

fn wave(m: &mut Model) -> Result<SystemId, DynError> {
    let w = m.insert_leaf(LeafSystem::new(SquareWave::build));
    m.leaf_mut(w)?.inputs.set_scalar("amplitude", 50.0)?;
    m.leaf_mut(w)?.inputs.set_scalar("freq", 0.1)?;
    Ok(w)
}

fn spring(m: &mut Model) -> Result<SystemId, DynError> {
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    let i = &mut m.leaf_mut(msd)?.inputs;
    i.set_scalar("b", 80.0)?;
    i.set_scalar("m", 50.0)?;
    i.set_scalar("f", 0.0)?;
    Ok(msd)
}

/// `final class ControlledSpring: SimCompositeSystem`.
fn controlled_spring(m: &mut Model) -> Result<SystemId, DynError> {
    let c = m.insert_composite();
    let wave_sys = wave(m)?;
    m.add_subsystem(c, wave_sys, "wave_sys")?;
    let msd = spring(m)?;
    m.add_subsystem(c, msd, "msd")?;
    m.connect(wave_sys, "signal", msd, "f")?;
    m.add_input_port(c, "amp", "wave_sys", "amplitude", "amplitude of wave")?;
    m.add_output_port(c, "out", "msd", "x1", "position")?;
    m.add_output_port(c, "signal", "wave_sys", "signal", "signal from wave")?;
    Ok(c)
}

/// `final class CompositeSpring: SimCompositeSystem`.
fn composite_spring(m: &mut Model) -> Result<SystemId, DynError> {
    let c = m.insert_composite();
    let msd = spring(m)?;
    m.add_subsystem(c, msd, "msd")?;
    m.add_port_in(c, "force", 0.0, "force acting on mass")?;
    m.connect_port_in(c, "force", msd, "f")?;
    m.add_output_port(c, "position", "msd", "x1", "Position")?;
    Ok(c)
}

/// `final class NestedCompositeSpring: SimCompositeSystem`.
fn nested_composite_spring(m: &mut Model) -> Result<SystemId, DynError> {
    let c = m.insert_composite();
    let comp_spring = composite_spring(m)?;
    m.add_subsystem(c, comp_spring, "composite_spring")?;
    m.add_port_in(c, "force", 0.0, "force acting on mass")?;
    m.connect_port_in(c, "force", comp_spring, "force")?;
    m.add_port_out(c, "position", 0.0, "Position of the mass")?;
    m.connect_port_out(c, "position", comp_spring, "position")?;
    Ok(c)
}

/// `CompositeSquareWave`, or with `nested` `NestedCompositeSquareWave` (which wraps a `CompositeSquareWave`).
fn square_wave_composite(m: &mut Model, nested: bool) -> Result<SystemId, DynError> {
    let c = m.insert_composite();
    let wave_sys = if nested {
        let inner = square_wave_composite(m, false)?;
        m.set_mut(inner, SetKind::Inputs)?.set_scalar("amplitude", 50.0)?;
        m.set_mut(inner, SetKind::Inputs)?.set_scalar("freq", 0.1)?;
        inner
    } else {
        wave(m)?
    };
    m.add_subsystem(c, wave_sys, "wave_sys")?;
    m.add_port_in(c, "freq", 0.0, "frequency of wave")?;
    m.connect_port_in(c, "freq", wave_sys, "freq")?;
    m.add_port_in(c, "amplitude", 0.0, "amplitude of wave")?;
    m.connect_port_in(c, "amplitude", wave_sys, "amplitude")?;
    m.add_port_out(c, "signal", 0.0, "signal from wave")?;
    m.connect_port_out(c, "signal", wave_sys, "signal")?;
    Ok(c)
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() < tol
}

#[test]
#[allow(clippy::excessive_precision)] // Swift's literals, verbatim
fn composite_spring_connections_and_store() -> Result<(), DynError> {
    // ControlledSpring with storeRecursively("x1").
    let mut sim1 = Simulation::new();
    let cd = controlled_spring(sim1.model_mut())?;
    sim1.model_mut().store_recursively(cd, "x1")?;
    sim1.model_mut().add_root(cd, None)?;
    sim1.simulate(2.0, 0.1, Solver::rk4())?;
    let m1 = sim1.model();
    assert!(near(m1.set(cd, SetKind::Outputs)?.get_scalar("out")?, X1_AT_2S, 1e-10));
    let child_msd = m1.child_by_name(cd, "msd")?;
    assert_eq!(m1.results(child_msd)?.times().len(), 21);
    let last = m1.results(child_msd)?.series("x1")?.last().copied().unwrap_or(f64::NAN);
    assert!(near(last, X1_AT_2S, 1e-10));

    // CompositeSquareWave and NestedCompositeSquareWave driving a top-level spring.
    for nested in [false, true] {
        let mut sim = Simulation::new();
        let m = sim.model_mut();
        let sw = square_wave_composite(m, nested)?;
        let msd = spring(m)?;
        m.add_root(msd, None)?;
        m.set_mut(sw, SetKind::Inputs)?.set_scalar("amplitude", 50.0)?;
        m.set_mut(sw, SetKind::Inputs)?.set_scalar("freq", 0.1)?;
        m.add_root(sw, None)?;
        m.connect(sw, "signal", msd, "f")?;
        sim.simulate(2.0, 0.1, Solver::rk4())?;
        assert!(near(sim.model().leaf(msd)?.states.get_scalar("x1")?, X1_AT_2S, 1e-10));
    }

    // CompositeSpring and NestedCompositeSpring driven by a top-level square wave.
    for nested in [false, true] {
        let mut sim = Simulation::new();
        let m = sim.model_mut();
        let msd_comp = if nested {
            nested_composite_spring(m)?
        } else {
            composite_spring(m)?
        };
        m.add_root(msd_comp, None)?;
        let sw = wave(m)?;
        m.add_root(sw, None)?;
        m.connect(sw, "signal", msd_comp, "force")?;
        sim.simulate(2.0, 0.1, Solver::rk4())?;
        assert!(near(
            sim.model().set(msd_comp, SetKind::Outputs)?.get_scalar("position")?,
            X1_AT_2S,
            1e-10
        ));
    }

    // Store on a composite output port.
    let mut sim_store = Simulation::new();
    let store_comp = composite_spring(sim_store.model_mut())?;
    sim_store.model_mut().add_root(store_comp, None)?;
    sim_store.model_mut().store(store_comp, "position")?;
    sim_store.simulate(2.0, 0.1, Solver::rk4())?;
    let position = sim_store.model().results(store_comp)?.series("position")?;
    assert!(near(position[5], 0.90450499444532406, 1e-7));
    assert!(near(position.last().copied().unwrap_or(f64::NAN), X1_AT_2S, 1e-7));
    Ok(())
}
