// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim's own tests, pysim/tests/ (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from Python to Swift, and from Swift to Rust; run by event handlers and scenario documents too.

//! The networked PID loop of Swift `HybridOracleTests` (c) and `HybridRecordedTraceTests.networkedPID`.

use super::{Event, Handlers, set_input};
use sarita_sim::VirtualTime;
use sarita_sim::hybrid::sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, SystemId};
use sarita_sim::hybrid::{HybridContext, HybridHandler};

/// The PID loop of Swift `HybridOracleTests` (c): a mass-spring-damper `plant` (b = 50, storing `x1`) whose
/// `x1`, `x2` feed a `DiscretePID` `pid` (storing `outsig`); its output drives the plant's `f` directly if
/// `connect`, else not at all (the bridge carries it as events).
pub fn pid_loop(connect: bool) -> Result<(Simulation, SystemId, SystemId), DynError> {
    let mut sim = Simulation::new();
    let plant = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(plant, Some("plant"))?;
    sim.model_mut().store(plant, "x1")?;
    set_input(&mut sim, plant, "b", 50.0)?;
    let pid = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(DiscretePID::build));
    sim.model_mut().add_root(pid, Some("pid"))?;
    for (name, value) in [
        ("refsig", 1.0),
        ("plim", 400.0),
        ("stepsize", 0.3),
        ("d", 1.0),
    ] {
        set_input(&mut sim, pid, name, value)?;
    }
    sim.model_mut().store(pid, "outsig")?;
    sim.model_mut().connect(plant, "x1", pid, "insig")?;
    sim.model_mut().connect(plant, "x2", pid, "dsig")?;
    if connect {
        sim.model_mut().connect(pid, "outsig", plant, "f")?;
    }
    Ok((sim, plant, pid))
}

/// The networked PID's handlers: each discrete update sends the PID's output as an `ACTUATE` event at zero delay;
/// the event sets the plant's force.
pub fn pid_handlers(plant: SystemId, pid: SystemId) -> impl HybridHandler<DynError> {
    Handlers {
        on_event: move |event: &Event, ctx: &mut HybridContext<'_>| {
            if event.payload.tag == "ACTUATE"
                && let Some(force) = event
                    .payload
                    .hybrid_values()
                    .and_then(|v| v.first().copied())
            {
                set_input(ctx.simulation_mut(), plant, "f", force)?;
            }
            Ok(())
        },
        on_discrete: move |ctx: &mut HybridContext<'_>| {
            let out = ctx
                .simulation()
                .model()
                .leaf(pid)?
                .outputs
                .get_scalar("outsig")?;
            ctx.schedule_values(VirtualTime::ZERO, 0, "ACTUATE", &[out]);
            Ok(())
        },
    }
}
