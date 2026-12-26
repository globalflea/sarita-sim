// Copyright (c) 2026 the Sarita project authors

//! Gate 6's networked PID loop (Swift `ExplorerFixtures.networkedPID`, seed 11, drop rate 0.01, link
//! `.topology`) as a hybrid scenario, for `bench-explorer`; the same model as `tests/hybrid_monitor_support/pid.rs`.
//! Plant `m = 1 kg, b = 20 N·s/m, k = 50 N/m` at rest at `x = 0.5 m` under `f = 25 N`; `DiscretePID` with
//! `p = 50`, `refsig = 1`, step 0.1 s. The PID's output goes every 0.1 s over a lossy link (5 ms latency) to an
//! actuator that holds the last force; nothing for 0.25 s latches a fault (force 0 for 1 s). Settling property:
//! `◇[≤0.5 s] □[≤0.1 s] (x ∈ [0.48, 0.52])`. Runs to 3 s, sampled every 10 ms.

use sarita_sim::explorer::{HybridExplorationModel, HybridScenario};
use sarita_sim::hybrid::sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, SystemId};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridSimulation};
use sarita_sim::verification::{HybridProjection, SimProperty, TemporalFormula as F};
use sarita_sim::{
    ChoiceError, ExplorationProperties, FutureEventList, LinkProperties, Scheduled, SimEvent,
    SimulationClock, VirtualMesh, VirtualTime,
};
use thiserror::Error;

/// The seed Swift's gate and benchmark explore with.
pub const SEED: u64 = 11;

const DROP_RATE: f64 = 0.01;
const MS: u64 = 1_000_000;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_ticks(n * MS)
}

/// The model's errors.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ModelError {
    #[error(transparent)]
    Dyn(#[from] DynError),
    #[error(transparent)]
    Choice(#[from] ChoiceError),
}

/// What the settling monitor sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopState {
    x: f64,
}

pub struct LoopProjection {
    plant: SystemId,
}

impl HybridProjection for LoopProjection {
    type State = LoopState;

    /// The plant's position; NaN (a violation) if the plant could not be read.
    fn project(&self, simulation: &Simulation) -> LoopState {
        let x = simulation
            .model()
            .leaf(self.plant)
            .ok()
            .and_then(|leaf| leaf.states.get_scalar("x1").ok())
            .unwrap_or(f64::NAN);
        LoopState { x }
    }
}

/// The actuator end of the link and the PID's sender.
pub struct LoopHandler {
    plant: SystemId,
    pid: SystemId,
    mesh: VirtualMesh,
    last_received: VirtualTime,
    latched: bool,
}

fn set_force(ctx: &mut HybridContext<'_>, plant: SystemId, f: f64) -> Result<(), DynError> {
    ctx.simulation_mut()
        .model_mut()
        .leaf_mut(plant)?
        .inputs
        .set_scalar("f", f)
}

impl HybridHandler<ModelError> for LoopHandler {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), ModelError> {
        match event.payload.tag.as_str() {
            "ACTUATE" => {
                let force = event
                    .payload
                    .hybrid_values()
                    .and_then(|v| v.first().copied());
                let Some(force) = force.filter(|_| !self.latched) else {
                    return Ok(());
                };
                set_force(ctx, self.plant, force)?;
                self.last_received = event.time;
                let armed = event.time.as_micros().to_string();
                ctx.schedule(ms(250), 0, SimEvent::new("WATCHDOG", armed));
            }
            "WATCHDOG" => {
                if self.latched
                    || event.payload.description != self.last_received.as_micros().to_string()
                {
                    return Ok(());
                }
                self.latched = true;
                set_force(ctx, self.plant, 0.0)?;
                ctx.schedule_tag(ms(1_000), "UNLATCH");
            }
            "UNLATCH" => self.latched = false,
            _ => {}
        }
        Ok(())
    }

    fn on_discrete_step(&mut self, ctx: &mut HybridContext<'_>) -> Result<(), ModelError> {
        let out = ctx
            .simulation()
            .model()
            .leaf(self.pid)?
            .outputs
            .get_scalar("outsig")?;
        let now = ctx.time();
        let routed = self.mesh.route("pid", "plant", now, ctx.oracle())?;
        if let Some(arrival) = routed.arrival() {
            ctx.schedule_values(arrival - now, 0, "ACTUATE", &[out]);
        }
        Ok(())
    }
}

fn make_loop() -> Result<(Simulation, SystemId, SystemId), DynError> {
    let mut sim = Simulation::new();
    let plant = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(plant, Some("plant"))?;
    let leaf = sim.model_mut().leaf_mut(plant)?;
    for (name, value) in [("m", 1.0), ("b", 20.0), ("k", 50.0), ("f", 25.0)] {
        leaf.inputs.set_scalar(name, value)?;
    }
    leaf.states.set_scalar("x1", 0.5)?;
    leaf.states.set_scalar("x2", 0.0)?;
    let pid = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(DiscretePID::build));
    sim.model_mut().add_root(pid, Some("pid"))?;
    let leaf = sim.model_mut().leaf_mut(pid)?;
    for (name, value) in [
        ("p", 50.0),
        ("refsig", 1.0),
        ("plim", 1_000.0),
        ("stepsize", 0.1),
    ] {
        leaf.inputs.set_scalar(name, value)?;
    }
    sim.model_mut().connect(plant, "x1", pid, "insig")?;
    Ok((sim, plant, pid))
}

fn settles() -> ExplorationProperties<LoopState> {
    let band = SimProperty::within("x", 0.48, 0.52, |s: &LoopState| s.x).with_unit("m");
    let settled = F::eventually_within(ms(500), F::always_within(ms(100), F::atom(band)));
    ExplorationProperties {
        bounded_formulas: vec![("settles".to_owned(), settled)],
        ..ExplorationProperties::default()
    }
}

pub type Build =
    Box<dyn FnMut() -> Result<HybridExplorationModel<LoopHandler, LoopProjection>, ModelError>>;

/// Gate 6's scenario, run to 3 s sampled every 10 ms.
pub fn networked_pid() -> HybridScenario<LoopHandler, LoopProjection, ModelError, Build> {
    let build: Build = Box::new(|| {
        let (sim, plant, pid) = make_loop()?;
        let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
        hybrid
            .fel_mut()
            .schedule(ms(250), 0, SimEvent::new("WATCHDOG", "0"));
        let mut mesh = VirtualMesh::new(LinkProperties::default());
        mesh.set_link(
            "pid",
            "plant",
            LinkProperties::new(ms(5), VirtualTime::ZERO, DROP_RATE),
        );
        let handler = LoopHandler {
            plant,
            pid,
            mesh,
            last_received: VirtualTime::ZERO,
            latched: false,
        };
        let projection = LoopProjection { plant };
        Ok(HybridExplorationModel::new(
            hybrid,
            handler,
            projection,
            ms(3_000),
            ms(10),
        ))
    });
    HybridScenario::new("networked-pid", settles(), build)
}
