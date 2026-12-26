// Copyright (c) 2026 the Sarita project authors

//! The Swift hybrid oracle tests (`HybridOracleTests`) with Swift's expected values.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `emptyFELMatchesSimulateExactly` | `an_empty_event_list_matches_simulate_bit_for_bit` |
//! | `adaptiveSolversMatchAnalytic` | `adaptive_solvers_land_on_the_grid_and_match_the_closed_form` |
//! | `bouncingBallImpactTimes` | `bouncing_ball_state_events_land_on_the_impact_times` |
//! | `zeroLatencyNetworkMatchesDirectConnection` | `a_pid_loop_over_zero_latency_events_matches_the_direct_loop` |

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, SystemId};
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunSummary, HybridSimulation, NoHandler,
    STATE_EVENT_PRIORITY, STATE_EVENT_TAG,
};
use sarita_sim::{FutureEventList, SimulationClock};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

fn bridge(sim: Simulation) -> HybridSimulation {
    HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new())
}

fn msd(sim: &mut Simulation, name: &str) -> std::result::Result<SystemId, DynError> {
    let id = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(id, Some(name))?;
    Ok(id)
}

fn run(hybrid: &mut HybridSimulation, req: HybridRunRequest) -> Result<HybridRunSummary> {
    let status = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    Ok(*status.finished().expect("finished"))
}

/// Analytic `x1(t)` of `MassSpringDamper` with its defaults (`m = 100, k = 50, b = 1, x1(0) = 1, x2(0) = 0`).
fn msd_exact(t: f64) -> f64 {
    let zeta = 1.0 / (2.0 * (100.0f64 * 50.0).sqrt());
    let omega0 = (50.0f64 / 100.0).sqrt();
    let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
    (-zeta * omega0 * t).exp()
        * ((omega_d * t).cos() + zeta * omega0 / omega_d * (omega_d * t).sin())
}

#[test]
fn an_empty_event_list_matches_simulate_bit_for_bit() -> Result<()> {
    let mut reference = Simulation::new();
    let r = msd(&mut reference, "MassSpringDamper")?;
    reference.model_mut().store(r, "x1")?;
    reference.model_mut().store(r, "x2")?;
    reference.simulate(10.0, 1.0 / 64.0, Solver::rk4())?;

    let mut sim = Simulation::new();
    let h = msd(&mut sim, "MassSpringDamper")?;
    sim.model_mut().store(h, "x1")?;
    sim.model_mut().store(h, "x2")?;
    let mut hybrid = bridge(sim);
    let summary = run(&mut hybrid, HybridRunRequest::new(secs(10), us(15_625)))?;
    assert_eq!(summary.reached, secs(10));
    let s = hybrid.simulation();
    assert_eq!(times(s, h), times(&reference, r));
    let bits = |v: Vec<f64>| v.into_iter().map(f64::to_bits).collect::<Vec<_>>();
    assert_eq!(bits(series(s, h, "x1")), bits(series(&reference, r, "x1")));
    assert_eq!(bits(series(s, h, "x2")), bits(series(&reference, r, "x2")));
    assert_eq!(times(s, h).len(), 641);
    Ok(())
}

#[test]
fn adaptive_solvers_land_on_the_grid_and_match_the_closed_form() -> Result<()> {
    for solver in [Solver::cash_karp(), Solver::dormand_prince5()] {
        let solver = solver.with_tolerances(1e-10, 1e-9);
        let mut sim = Simulation::new();
        let id = msd(&mut sim, "MassSpringDamper")?;
        sim.model_mut().store(id, "x1")?;
        let mut hybrid = bridge(sim);
        run(
            &mut hybrid,
            HybridRunRequest::new(secs(20), ms(250)).with_solver(solver),
        )?;
        let (t, x1) = (
            times(hybrid.simulation(), id),
            series(hybrid.simulation(), id, "x1"),
        );
        assert_eq!(t.len(), 81, "{}", solver.name());
        for (k, (t, x1)) in t.iter().zip(&x1).enumerate() {
            assert_eq!(*t, k as f64 * 0.25, "{}", solver.name());
            assert!(
                (x1 - msd_exact(*t)).abs() <= 1e-7,
                "{}: x1({t})",
                solver.name()
            );
        }
    }
    Ok(())
}

#[test]
fn bouncing_ball_state_events_land_on_the_impact_times() -> Result<()> {
    let (h0, g, e) = (10.0, 9.81, 0.8);
    for solver in [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
    ] {
        let mut sim = Simulation::new();
        let ball = sim
            .model_mut()
            .insert_leaf(LeafSystem::new(|d| BouncingBall::build(d, h0, g)));
        sim.model_mut()
            .leaf_mut(ball)?
            .add_break_smaller("h", 0.0)?;
        sim.model_mut().add_root(ball, Some("ball"))?;
        let mut hybrid = bridge(sim);
        let mut impacts: Vec<Event> = Vec::new();
        let mut handler = on_event(|event: &Event, ctx| {
            if event.payload.tag != STATE_EVENT_TAG {
                return Ok(());
            }
            impacts.push(event.clone());
            let d = ctx.simulation_mut().model_mut().leaf_mut(ball)?;
            let v = d.states.get_scalar("v")?;
            d.states.set_scalar("v", -e * v)?;
            d.states.set_scalar("h", 0.0)
        });
        let req = HybridRunRequest::new(secs(8), ms(10)).with_solver(solver);
        let summary = *hybrid
            .run(&req, &mut generator(), &mut handler, None)?
            .finished()
            .expect("finished");

        // t₁ = √(2h₀/g); each rebound leaves at e·v and returns after 2·e·v/g.
        let t1 = (2.0 * h0 / g).sqrt();
        let mut expected = vec![t1];
        let mut speed = g * t1;
        loop {
            speed *= e;
            let next = expected[expected.len() - 1] + 2.0 * speed / g;
            if next > 8.0 {
                break;
            }
            expected.push(next);
        }
        assert_eq!(impacts.len(), expected.len(), "{}", solver.name());
        assert_eq!(summary.state_events, expected.len());
        for (n, (event, exact)) in impacts.iter().zip(&expected).enumerate() {
            let (micros, exact_micros) = (event.time.as_micros() as f64, exact * 1e6);
            assert!(
                micros >= exact_micros - 4.0 * n as f64,
                "{} impact {n}",
                solver.name()
            );
            assert!(
                (micros - exact_micros).abs() <= 1.0 + 4.0 * n as f64,
                "{} impact {n}",
                solver.name()
            );
            assert_eq!(event.payload.description, "ball.h");
            assert_eq!(event.priority, STATE_EVENT_PRIORITY);
        }
    }
    Ok(())
}

#[test]
fn a_pid_loop_over_zero_latency_events_matches_the_direct_loop() -> Result<()> {
    let (mut direct, direct_plant, direct_pid) = pid_loop(true)?;
    direct.simulate(5.0, 0.1, Solver::rk4())?;

    let (sim, plant, pid) = pid_loop(false)?;
    let mut hybrid = bridge(sim);
    let mut handler = pid_handlers(plant, pid);
    let req = HybridRunRequest::new(secs(5), ms(100));
    let summary = *hybrid
        .run(&req, &mut generator(), &mut handler, None)?
        .finished()
        .expect("finished");
    assert_eq!(
        summary.dispatched_events, 16,
        "PID updates at 0.3 s, 0.6 s, …, 4.8 s"
    );
    let s = hybrid.simulation();
    assert_eq!(times(s, plant).len(), times(&direct, direct_plant).len());
    for (a, b) in times(s, plant).iter().zip(times(&direct, direct_plant)) {
        assert!((a - b).abs() <= 1e-12);
    }
    for (a, b) in series(s, plant, "x1")
        .iter()
        .zip(series(&direct, direct_plant, "x1"))
    {
        assert!((a - b).abs() <= 1e-12);
    }
    // simulate() records the old output at a PID update; the bridge records the post-event value.
    let (net, direct) = (
        series(s, pid, "outsig"),
        series(&direct, direct_pid, "outsig"),
    );
    assert!(net.len() == 51 && direct.len() == 51);
    for k in 0..50 {
        let updates_here = k > 0 && k % 3 == 0;
        let want = if updates_here {
            direct[k + 1]
        } else {
            direct[k]
        };
        assert!((net[k] - want).abs() <= 1e-10, "outsig sample {k}");
    }
    Ok(())
}
