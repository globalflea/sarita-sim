// Copyright (c) 2026 the Sarita project authors

//! Models and a minimal boundary loop for the hybrid-horizon tests. The loop makes the calls Swift's
//! `HybridSimulation.advanceLoop` makes for a run whose only events are state
//! crossings: settle (event, then due discrete updates, each followed by output propagation), sample, plan, horizon.

use sarita_sim_dynamics::{
    DynError, Dynamics, HybridGrid, HybridModel, HybridStepper, LeafData, Simulation, StateCrossing, VarRef,
};

/// A ball under gravity: `y' = v`, `v' = −g`; output `height` mirrors `y`.
pub struct Ball {
    pub y: VarRef,
    pub v: VarRef,
    dy: VarRef,
    dv: VarRef,
    height: VarRef,
}

impl Ball {
    pub const G: f64 = 9.81;

    pub fn build(y0: f64, d: &mut LeafData) -> Self {
        let (y, dy) = d.state("y", "dy", y0, "height");
        let (v, dv) = d.state("v", "dv", 0.0, "velocity");
        let height = d.output("height", y0, "height");
        Self { y, v, dy, dv, height }
    }
}

impl Dynamics for Ball {
    fn type_name(&self) -> &str {
        "Ball"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let (y, v) = (d.states.get(self.y), d.states.get(self.v));
        d.ders.set(self.dy, v)?;
        d.ders.set(self.dv, -Self::G)?;
        d.outputs.set(self.height, y)
    }
}

/// What a boundary loop did.
#[derive(Default, Debug)]
pub struct LoopRun {
    pub crossings: Vec<StateCrossing>,
    pub horizons: usize,
    pub reached: i64,
}

/// Swift's boundary loop from `start` to `end` with no event list: a crossing schedules a state event at its µs,
/// handled there by `on_event` before the sample is taken.
#[allow(clippy::too_many_arguments)]
pub fn boundary_loop(
    sim: &mut Simulation,
    model: &HybridModel,
    grid: HybridGrid,
    stepper: &mut HybridStepper,
    last_sample_index: &mut i64,
    start: i64,
    end: i64,
    mut on_event: impl FnMut(&mut Simulation, &StateCrossing) -> Result<(), DynError>,
) -> Result<LoopRun, DynError> {
    let mut run = LoopRun::default();
    let mut pending: Option<StateCrossing> = None;
    let mut now = start;
    loop {
        // settle: events due now, then discrete updates due now, each followed by output propagation
        if let Some(c) = pending.take_if(|c| c.micros <= now) {
            on_event(sim, &c)?;
            sim.propagate_outputs(model, now, grid)?;
            run.crossings.push(c);
        }
        while sim.next_discrete_update_micros(model)?.is_some_and(|d| d <= now) {
            sim.run_due_discrete_systems(model, now, grid)?;
            sim.propagate_outputs(model, now, grid)?;
        }
        if let Some(k) = grid.sample_index(now).filter(|&k| k > *last_sample_index) {
            sim.observe_sample(model, now, grid)?;
            *last_sample_index = k;
        }
        if now >= end {
            break;
        }
        let mut next = end;
        if let Some(c) = &pending {
            next = next.min(c.micros);
        }
        if let Some(d) = sim.next_discrete_update_micros(model)? {
            next = next.min(d);
        }
        if next <= now {
            continue;
        }
        run.horizons += 1;
        if let Some(c) = sim.integrate_hybrid_horizon(model, now, next, grid, stepper, last_sample_index)? {
            next = c.micros;
            pending = Some(c);
        }
        now = next;
    }
    sim.finish_hybrid_run(model)?;
    run.reached = now;
    Ok(run)
}
