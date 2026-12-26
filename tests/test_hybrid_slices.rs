// Copyright (c) 2026 the Sarita project authors

//! Checks beyond Swift's tests: a run in slices (any step budget, pauses between slices) equals the
//! uninterrupted run bit for bit (model, stores, event list, clock, keyframes, observations, summary); a seeded
//! run with random handler decisions is deterministic.

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{
    DynError, LeafSystem, SimSnapshot, Simulation, Solver,
};
use sarita_sim::hybrid::{
    HybridError, HybridHandler, HybridKeyframe, HybridRunObserver, HybridRunRequest,
    HybridRunStatus, HybridRunSummary, HybridSimulation, STATE_EVENT_TAG,
};
use sarita_sim::{
    ChoicePoint, FutureEventList, FutureEventListSnapshot, RecordingOracle, SimEvent,
    SimObservation, SimulationClock, VirtualTime,
};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// Everything a run leaves behind.
#[derive(Debug, PartialEq)]
struct Outcome {
    summaries: Vec<HybridRunSummary>,
    model: SimSnapshot,
    stores: Vec<Vec<u64>>,
    fel: FutureEventListSnapshot<SimEvent>,
    clock: VirtualTime,
    keyframes: Vec<HybridKeyframe>,
    observations: Vec<SimObservation>,
    captured: Vec<VirtualTime>,
    log: Vec<usize>,
}

/// Runs `req` to the end, in slices of `budget` steps (pausing and resuming the clock between slices when
/// `pause`), handing each slice the same handler and observer. A handler stop resumes once.
fn drive(
    hybrid: &mut HybridSimulation,
    req: HybridRunRequest,
    budget: Option<u64>,
    pause: bool,
    handler: &mut impl HybridHandler<DynError>,
) -> Result<Outcome> {
    let mut req = req;
    req.max_steps = budget;
    let mut oracle = RecordingOracle::seeded(7);
    let mut observer = Recorder::default();
    let mut summaries = Vec::new();
    let mut slices = 0;
    loop {
        slices += 1;
        assert!(slices < 1_000_000, "no progress");
        let status = hybrid.run(
            &req,
            &mut oracle,
            handler,
            Some(&mut observer as &mut dyn HybridRunObserver<DynError>),
        )?;
        match status {
            HybridRunStatus::Finished(summary) => {
                summaries.push(summary);
                if summary.reached >= req.until {
                    break;
                }
            }
            HybridRunStatus::Suspended { .. } if pause => hybrid.clock_mut().pause(),
            HybridRunStatus::Paused { .. } => hybrid.clock_mut().resume(),
            HybridRunStatus::Suspended { .. } => {}
        }
    }
    if budget.is_some() {
        assert!(slices > 2, "the budget cut the run into slices");
    }
    let sim = hybrid.simulation();
    let mut stores = Vec::new();
    for &id in sim.model().roots() {
        let results = sim.model().results(id).map_err(HybridError::Dynamics)?;
        stores.push(results.times().iter().map(|t| t.to_bits()).collect());
        for name in results.store_names() {
            stores.push(results.series(name)?.iter().map(|v| v.to_bits()).collect());
        }
    }
    Ok(Outcome {
        summaries,
        model: sim.snapshot()?,
        stores,
        fel: hybrid.fel().snapshot(),
        clock: hybrid.clock().now(),
        keyframes: hybrid.store().all().cloned().collect(),
        observations: observer.seen,
        captured: observer.keyframes,
        log: oracle.log().outcomes(),
    })
}

/// A bouncing ball whose impacts also draw a random restitution through the oracle and sometimes stop the run;
/// a ticking discrete system schedules a zero-delay `PING` that the handler answers with a `PONG` 1 ms later.
fn scenario(solver: Solver) -> Result<(HybridSimulation, HybridRunRequest)> {
    let mut sim = Simulation::new();
    let ball = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(|d| BouncingBall::build(d, 2.0, 9.81)));
    sim.model_mut()
        .leaf_mut(ball)?
        .add_break_smaller("h", 0.0)?;
    sim.model_mut().add_root(ball, Some("ball"))?;
    sim.model_mut().store(ball, "h")?;
    add_tick(&mut sim, "tick", 70_000)?;
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    hybrid
        .fel_mut()
        .schedule(ms(250), 0, SimEvent::tagged("KICK"));
    let req = HybridRunRequest::new(secs(3), ms(50))
        .with_solver(solver)
        .with_keyframes(ms(200));
    Ok((hybrid, req))
}

fn scenario_handler() -> impl HybridHandler<DynError> {
    Handlers {
        on_event: |event: &Event, ctx: &mut sarita_sim::hybrid::HybridContext<'_>| {
            match event.payload.tag.as_str() {
                STATE_EVENT_TAG => {
                    let lossy = ctx
                        .choose_bernoulli(&ChoicePoint::custom("lossy"), 0.5)
                        .map_err(|e| DynError::InvalidConfiguration(e.to_string()))?;
                    let e = if lossy { 0.6 } else { 0.85 };
                    let id = ctx.simulation().model().roots()[0];
                    let d = ctx.simulation_mut().model_mut().leaf_mut(id)?;
                    let v = d.states.get_scalar("v")?;
                    d.states.set_scalar("v", -e * v)?;
                    d.states.set_scalar("h", 0.0)?;
                    if lossy && ctx.time() > secs(1) {
                        ctx.stop();
                    }
                }
                "PING" => _ = ctx.schedule_tag(ms(1), "PONG"),
                "KICK" => {
                    let id = ctx.simulation().model().roots()[0];
                    ctx.simulation_mut()
                        .model_mut()
                        .leaf_mut(id)?
                        .states
                        .set_scalar("v", 1.0)?;
                }
                _ => {}
            }
            Ok(())
        },
        on_discrete: |ctx: &mut sarita_sim::hybrid::HybridContext<'_>| {
            ctx.schedule_tag(VirtualTime::ZERO, "PING");
            Ok(())
        },
    }
}

#[test]
fn a_run_in_slices_equals_the_uninterrupted_run_bit_for_bit() -> Result<()> {
    for solver in [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
        Solver::dormand_prince5().with_dense_output(false),
    ] {
        let (mut hybrid, req) = scenario(solver)?;
        let whole = drive(&mut hybrid, req, None, false, &mut scenario_handler())?;
        assert!(
            whole.summaries[0].stopped_by_handler,
            "{}: the scenario stops and resumes",
            solver.name()
        );
        assert!(
            whole
                .summaries
                .iter()
                .map(|s| s.state_events)
                .sum::<usize>()
                >= 2
        );
        assert!(!whole.keyframes.is_empty() && !whole.log.is_empty());
        for (budget, pause) in [(1, false), (2, true), (5, false), (64, true)] {
            let (mut hybrid, req) = scenario(solver)?;
            let sliced = drive(
                &mut hybrid,
                req,
                Some(budget),
                pause,
                &mut scenario_handler(),
            )?;
            assert_eq!(
                sliced,
                whole,
                "{} in slices of {budget} (pause {pause})",
                solver.name()
            );
        }
    }
    Ok(())
}

#[test]
fn a_seeded_run_is_deterministic() -> Result<()> {
    let run = || -> Result<Outcome> {
        let (mut hybrid, req) = scenario(Solver::dormand_prince5())?;
        drive(&mut hybrid, req, None, false, &mut scenario_handler())
    };
    let (a, b) = (run()?, run()?);
    assert_eq!(a, b);
    let dispatched: Vec<_> = a
        .observations
        .iter()
        .filter(|o| matches!(o.point, sarita_sim::SimObservationPoint::Event { .. }))
        .collect();
    assert!(dispatched.len() > 10);
    Ok(())
}
