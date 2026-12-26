// Copyright (c) 2026 the Sarita project authors

//! A networked PID loop (the Swift reference's `ExplorerFixtures.networkedPID`)
//! as a `HybridScenario`, with Swift's made-up parameters: plant `m = 1 kg,
//! b = 20 N·s/m, k = 50 N/m` at rest at its equilibrium `x = 0.5 m` under `f = 25 N`; `DiscretePID` with `p = 50`,
//! `refsig = 1`, step 0.1 s, whose output `50·(1 − 0.5) = 25 N` holds the plant there. The output goes every 0.1 s
//! over a lossy link (drop rate 0.01, 5 ms latency) to an actuator that holds the last force it got; if nothing
//! arrives for 0.25 s its watchdog latches a fault: force 0 for 1 s, packets ignored.

use super::{ModelError, ms, secs};
use sarita_sim::explorer::{HybridExplorationModel, HybridScenario};
use sarita_sim::hybrid::sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, SystemId};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridSimulation};
use sarita_sim::verification::{HybridProjection, SimProperty, TemporalFormula as F};
use sarita_sim::{
    ChoiceKind, ChoicePoint, ExplorationProperties, FutureEventList, LinkProperties, Scheduled,
    SimEvent, SimulationClock, VirtualMesh, VirtualTime,
};

pub const DROP_RATE: f64 = 0.01;

pub fn link_latency() -> VirtualTime {
    ms(5)
}

/// Two missed packets leave a gap of 0.3 s > 0.25 s; one leaves 0.2 s + latency < 0.25 s.
pub fn watchdog() -> VirtualTime {
    ms(250)
}

/// What the settling monitor sees of the loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopState {
    pub x: f64,
}

pub struct LoopProjection {
    plant: SystemId,
}

impl HybridProjection for LoopProjection {
    type State = LoopState;

    fn project(&self, simulation: &Simulation) -> LoopState {
        let leaf = simulation.model().leaf(self.plant).expect("the plant");
        LoopState {
            x: leaf.states.get_scalar("x1").expect("x1"),
        }
    }
}

/// How the handler decides the actuation link's drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActuationLink {
    /// `VirtualMesh::route` over the link `pid->plant`.
    Topology,
    /// `HybridContext::choose_bernoulli` on the mesh's choice point and a fixed latency (the reference).
    ChooseBernoulli,
}

/// The actuator end of the link and the PID's sender.
pub struct LoopHandler {
    plant: SystemId,
    pid: SystemId,
    link: ActuationLink,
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
                ctx.schedule(watchdog(), 0, SimEvent::new("WATCHDOG", armed));
            }
            "WATCHDOG" => {
                if self.latched
                    || event.payload.description != self.last_received.as_micros().to_string()
                {
                    return Ok(());
                }
                self.latched = true;
                set_force(ctx, self.plant, 0.0)?;
                ctx.schedule_tag(secs(1), "UNLATCH");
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
        let delay = match self.link {
            ActuationLink::Topology => {
                let now = ctx.time();
                let routed = self.mesh.route("pid", "plant", now, ctx.oracle())?;
                routed.arrival().map(|arrival| arrival - now)
            }
            ActuationLink::ChooseBernoulli => {
                let point = ChoicePoint::new(ChoiceKind::MeshDrop, "pid->plant", 2);
                let dropped = ctx.choose_bernoulli(&point, DROP_RATE)?;
                (!dropped).then(link_latency)
            }
        };
        if let Some(delay) = delay {
            ctx.schedule_values(delay, 0, "ACTUATE", &[out]);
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

/// The settling property, online and read as □ at every observation: `◇[≤0.5 s] □[≤0.1 s] (x ∈ [0.48, 0.52])`.
pub fn settles() -> ExplorationProperties<LoopState> {
    let band = SimProperty::within("x", 0.48, 0.52, |s: &LoopState| s.x).with_unit("m");
    let settled = F::eventually_within(ms(500), F::always_within(ms(100), F::atom(band)));
    ExplorationProperties {
        bounded_formulas: vec![("settles".to_owned(), settled)],
        ..ExplorationProperties::default()
    }
}

pub type Build =
    Box<dyn FnMut() -> Result<HybridExplorationModel<LoopHandler, LoopProjection>, ModelError>>;

/// Gate 6's scenario, run to 3 s sampled every 10 ms (explore it with seed 11).
pub fn networked_pid(
    link: ActuationLink,
) -> HybridScenario<LoopHandler, LoopProjection, ModelError, Build> {
    let build: Build = Box::new(move || {
        let (sim, plant, pid) = make_loop()?;
        let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
        hybrid
            .fel_mut()
            .schedule(watchdog(), 0, SimEvent::new("WATCHDOG", "0"));
        let mut mesh = VirtualMesh::new(LinkProperties::default());
        let properties = LinkProperties::new(link_latency(), VirtualTime::ZERO, DROP_RATE);
        mesh.set_link("pid", "plant", properties);
        let handler = LoopHandler {
            plant,
            pid,
            link,
            mesh,
            last_received: VirtualTime::ZERO,
            latched: false,
        };
        let projection = LoopProjection { plant };
        Ok(HybridExplorationModel::new(
            hybrid,
            handler,
            projection,
            secs(3),
            ms(10),
        ))
    });
    HybridScenario::new("networked-pid", settles(), build)
}
