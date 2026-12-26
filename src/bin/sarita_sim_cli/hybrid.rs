// Copyright (c) 2026 the Sarita project authors

//! `bench-hybrid`: the cost of the hybrid bridge. A
//! `MassSpringDamper` (default parameters) integrated with RK4 for `seconds` at Δ = `dt_us` µs: once by
//! `simulate()`, once by the bridge with an empty event list (whose final state must equal `simulate()`'s), then by
//! the bridge with `n` events that each flip the plant's force between +1 and −1, at
//! `i·period − period/2` µs for `i` in 1…n, `period = duration / n`.

use crate::CliError;
use crate::args::Args;
use crate::output::{Report, per, say, time};
use sarita_sim::hybrid::sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, SystemId};
use sarita_sim::hybrid::{
    HybridContext, HybridHandler, HybridRunRequest, HybridSimulation, NoHandler,
};
use sarita_sim::{
    FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime, Xoshiro256StarStar,
};
use serde_json::json;

pub const OPTIONS: &[&str] = &["seconds", "dt-us", "events"];

fn make_model() -> Result<(Simulation, SystemId), DynError> {
    let mut sim = Simulation::new();
    let plant = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(plant, Some("plant"))?;
    Ok((sim, plant))
}

/// The plant's `(x1, x2)`.
fn state(sim: &Simulation, plant: SystemId) -> Result<(f64, f64), DynError> {
    let leaf = sim.model().leaf(plant)?;
    Ok((leaf.states.get_scalar("x1")?, leaf.states.get_scalar("x2")?))
}

/// Flips the plant's force at every event (Swift's `eventHandler`).
struct Flip {
    plant: SystemId,
    force: f64,
}

impl HybridHandler<DynError> for Flip {
    fn on_event(
        &mut self,
        _event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        self.force = -self.force;
        let leaf = ctx.simulation_mut().model_mut().leaf_mut(self.plant)?;
        leaf.inputs.set_scalar("f", self.force)
    }
}

/// One bridge run of the plant with `events` force flips; returns (events dispatched, final state).
fn bridge_run(
    request: &HybridRunRequest,
    duration_us: u64,
    events: u64,
) -> Result<(usize, (f64, f64)), CliError> {
    let (sim, plant) = make_model().map_err(CliError::failed)?;
    let mut bridge = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    if let Some(period) = duration_us.checked_div(events) {
        for i in 1..=events {
            let at = VirtualTime::from_micros(i * period - period / 2).map_err(CliError::failed)?;
            bridge.fel_mut().schedule(at, 0, SimEvent::tagged("FORCE"));
        }
    }
    let mut oracle = Xoshiro256StarStar::new(42);
    let status = if events == 0 {
        bridge.run::<DynError>(request, &mut oracle, &mut NoHandler, None)
    } else {
        let mut flip = Flip { plant, force: 1.0 };
        bridge.run(request, &mut oracle, &mut flip, None)
    }
    .map_err(CliError::failed)?;
    let summary = status
        .finished()
        .ok_or_else(|| CliError::Failed("the bridge run did not finish".to_owned()))?;
    let end = state(bridge.simulation(), plant).map_err(CliError::failed)?;
    Ok((summary.dispatched_events, end))
}

pub fn run(args: &Args) -> Result<(), CliError> {
    let seconds = args.positive("seconds", 1_000)?;
    let dt_us = args.positive("dt-us", 1_000)?;
    let event_counts = args.list("events", &[1_000_u64, 10_000, 100_000])?;
    let json = args.json;
    let duration_us = seconds
        .checked_mul(1_000_000)
        .ok_or_else(|| CliError::Usage("--seconds is too large".to_owned()))?;
    let steps = duration_us / dt_us;
    say(
        json,
        format!(
            "Hybrid bridge benchmark: MassSpringDamper, rk4, {seconds} s at Δ = {dt_us} µs ({steps} steps)"
        ),
    );
    let (direct, plant) = make_model().map_err(CliError::failed)?;
    let mut direct = direct;
    let dt = dt_us as f64 / 1e6;
    let (simulated, simulate_time) = time(|| direct.simulate(seconds as f64, dt, Solver::rk4()));
    simulated.map_err(CliError::failed)?;
    let direct_state = state(&direct, plant).map_err(CliError::failed)?;

    let until = VirtualTime::from_secs(seconds).map_err(CliError::failed)?;
    let interval = VirtualTime::from_micros(dt_us).map_err(CliError::failed)?;
    let request = HybridRunRequest::new(until, interval);
    let (empty, empty_time) = time(|| bridge_run(&request, duration_us, 0));
    let (_, empty_state) = empty?;
    let identical = empty_state.0.to_bits() == direct_state.0.to_bits()
        && empty_state.1.to_bits() == direct_state.1.to_bits();
    let ratio = empty_time.as_secs_f64() / simulate_time.as_secs_f64().max(1e-12);
    say(
        json,
        format!("  simulate():              {simulate_time:?}"),
    );
    say(
        json,
        format!(
            "  bridge, empty FEL:       {empty_time:?}  (×{ratio:.2}, final state identical: {identical})"
        ),
    );

    let mut report = Report::default();
    report.workload("seconds", seconds);
    report.workload("dt_us", dt_us);
    report.workload("events", event_counts.clone());
    report.workload("solver", "rk4");
    report.count("steps", steps);
    report.count("final_state_identical", identical);
    report.count(
        "final_x1_bits",
        format!("{:016x}", direct_state.0.to_bits()),
    );
    report.wall("simulate", simulate_time);
    report.wall("bridge_empty", empty_time);
    for &count in &event_counts {
        if count > duration_us {
            return Err(CliError::Usage(format!(
                "{count} events do not fit in {duration_us} µs"
            )));
        }
        let (result, elapsed) = time(|| bridge_run(&request, duration_us, count));
        let (dispatched, end) = result?;
        let over = per(elapsed.saturating_sub(empty_time), count);
        say(
            json,
            format!(
                "  bridge, {count} events:  {elapsed:?}  (≈ {over:?} per event over the empty run)"
            ),
        );
        report.count(
            &format!("events_{count}"),
            json!({
                "dispatched": dispatched,
                "final_x1_bits": format!("{:016x}", end.0.to_bits()),
            }),
        );
        report.wall(&format!("bridge_{count}_events"), elapsed);
    }
    if json {
        report.print_json("bench-hybrid");
    }
    Ok(())
}
