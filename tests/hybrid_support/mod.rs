// Copyright (c) 2026 the Sarita project authors

//! Models and handlers of the hybrid-bridge tests (Swift `RampSystem`, `BouncingBall`, `PeriodicTick`,
//! `CountingTick`, `SampleStopper`, `RampThresholdStop`), and a handler built from closures (test code only).

#![allow(dead_code)]

use sarita_sim::hybrid::sarita_sim_dynamics::{
    DynError, Dynamics, LeafData, LeafSystem, Simulation, SystemId, VarRef,
};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridSimulation};
use sarita_sim::{FutureEventList, Scheduled, SimEvent};
use sarita_sim::{SimulationClock, VirtualTime, Xoshiro256StarStar};

mod ball;
mod observers;
mod pid;

#[allow(unused_imports)] // each test file uses some of them
pub use ball::{BallHandler, ball_request, stochastic_ball};
#[allow(unused_imports)]
pub use observers::{RampThresholdStop, Recorder, SampleStopper};
#[allow(unused_imports)]
pub use pid::{pid_handlers, pid_loop};

pub type Event = Scheduled<SimEvent>;

pub fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

pub fn secs(n: u64) -> VirtualTime {
    VirtualTime::from_secs(n).expect("in range")
}

pub fn generator() -> Xoshiro256StarStar {
    Xoshiro256StarStar::new(42)
}

/// `dx/dt = u`, `x(0) = 0`; `u` is set by events. Counts `post_step` calls (Swift `RampSystem`).
pub struct Ramp {
    x: VarRef,
    dx: VarRef,
    u: VarRef,
    pub post_steps: usize,
}

impl Ramp {
    pub fn build(d: &mut LeafData) -> Self {
        let (x, dx) = d.state("x", "dx", 0.0, "");
        let u = d.input("u", 0.0, "");
        Self {
            x,
            dx,
            u,
            post_steps: 0,
        }
    }
}

impl Dynamics for Ramp {
    fn type_name(&self) -> &str {
        "RampSystem"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let u = d.inputs.get(self.u);
        d.ders.set(self.dx, u)
    }

    fn post_step(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.post_steps += 1;
        Ok(())
    }
}

/// Ball dropped from `h0`: `dh/dt = v`, `dv/dt = −g` (Swift `BouncingBall`).
pub struct BouncingBall {
    h: VarRef,
    dh: VarRef,
    v: VarRef,
    dv: VarRef,
    g: VarRef,
}

impl BouncingBall {
    pub fn build(d: &mut LeafData, h0: f64, g: f64) -> Self {
        let (h, dh) = d.state("h", "dh", h0, "");
        let (v, dv) = d.state("v", "dv", 0.0, "");
        let g = d.input("g", g, "");
        Self { h, dh, v, dv, g }
    }
}

impl Dynamics for BouncingBall {
    fn type_name(&self) -> &str {
        "BouncingBall"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let v = d.states.get(self.v);
        let g = d.inputs.get(self.g);
        d.ders.set(self.dh, v)?;
        d.ders.set(self.dv, -g)
    }
}

/// A discrete system with no states that updates every `period_micros`, first at 0 (Swift `PeriodicTick`); counts
/// its updates (Swift `CountingTick`).
pub struct PeriodicTick {
    period: f64,
    pub updates: usize,
}

impl PeriodicTick {
    pub fn build(d: &mut LeafData, period_micros: i64) -> Self {
        d.set_discrete(true);
        Self {
            period: period_micros as f64 / 1e6,
            updates: 0,
        }
    }
}

impl Dynamics for PeriodicTick {
    fn type_name(&self) -> &str {
        "PeriodicTick"
    }

    fn pre_sim(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        d.set_next_update(0.0);
        Ok(())
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        self.updates += 1;
        d.set_next_update(time + self.period);
        Ok(())
    }
}

/// A simulation with a ramp named `ramp` (storing `x` and `u` if `store`) and the bridge over it.
pub fn ramp_bridge(store: bool) -> (HybridSimulation, SystemId) {
    ramp_bridge_with(store, SimulationClock::new(), |_| Ok(()))
}

/// [`ramp_bridge`] on `clock`, with `extra` adding more root systems.
pub fn ramp_bridge_with(
    store: bool,
    clock: SimulationClock,
    extra: impl FnOnce(&mut Simulation) -> Result<(), DynError>,
) -> (HybridSimulation, SystemId) {
    let mut sim = Simulation::new();
    let id = sim.model_mut().insert_leaf(LeafSystem::new(Ramp::build));
    sim.model_mut().add_root(id, Some("ramp")).expect("root");
    if store {
        sim.model_mut().store(id, "x").expect("store x");
        sim.model_mut().store(id, "u").expect("store u");
    }
    extra(&mut sim).expect("extra systems");
    (
        HybridSimulation::new(sim, clock, FutureEventList::new()),
        id,
    )
}

/// Adds a `PeriodicTick` root named `name`.
pub fn add_tick(
    sim: &mut Simulation,
    name: &str,
    period_micros: i64,
) -> Result<SystemId, DynError> {
    let id = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(|d| PeriodicTick::build(d, period_micros)));
    sim.model_mut().add_root(id, Some(name))?;
    Ok(id)
}

pub fn set_input(
    sim: &mut Simulation,
    id: SystemId,
    name: &str,
    value: f64,
) -> Result<(), DynError> {
    sim.model_mut().leaf_mut(id)?.inputs.set_scalar(name, value)
}

pub fn state(sim: &Simulation, id: SystemId, name: &str) -> f64 {
    sim.model()
        .leaf(id)
        .expect("leaf")
        .states
        .get_scalar(name)
        .expect("state")
}

pub fn series(sim: &Simulation, id: SystemId, name: &str) -> Vec<f64> {
    sim.model()
        .results(id)
        .expect("results")
        .series(name)
        .expect("series")
        .to_vec()
}

pub fn times(sim: &Simulation, id: SystemId) -> Vec<f64> {
    sim.model().results(id).expect("results").times().to_vec()
}

/// Handlers from closures (an event closure and a discrete-step closure).
pub struct Handlers<F, G> {
    pub on_event: F,
    pub on_discrete: G,
}

pub type NoDiscrete = fn(&mut HybridContext<'_>) -> Result<(), DynError>;

/// Handlers with only an event closure.
pub fn on_event<F>(f: F) -> Handlers<F, NoDiscrete>
where
    F: FnMut(&Event, &mut HybridContext<'_>) -> Result<(), DynError>,
{
    Handlers {
        on_event: f,
        on_discrete: |_| Ok(()),
    }
}

impl<F, G> HybridHandler<DynError> for Handlers<F, G>
where
    F: FnMut(&Event, &mut HybridContext<'_>) -> Result<(), DynError>,
    G: FnMut(&mut HybridContext<'_>) -> Result<(), DynError>,
{
    fn on_event(&mut self, event: &Event, ctx: &mut HybridContext<'_>) -> Result<(), DynError> {
        (self.on_event)(event, ctx)
    }

    fn on_discrete_step(&mut self, ctx: &mut HybridContext<'_>) -> Result<(), DynError> {
        (self.on_discrete)(ctx)
    }
}
