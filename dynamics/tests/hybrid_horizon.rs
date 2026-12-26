// Copyright (c) 2026 the Sarita project authors

//! The hybrid horizon. A threshold crossing lands on the same µs as a fine-grained reference run; a bouncing
//! ball driven through Swift's boundary loop bounces when the closed form says; a horizon of zero length only
//! synchronises; a horizon in the past is a typed error; a snapshot taken mid-horizon (at a step budget and at a
//! paused sample) replays the same continuation bit for bit; stopping at a sample ends the horizon there.

mod common;

use common::hybrid_systems::{Ball, boundary_loop};
use sarita_sim_dynamics::library::VanDerPol;
use sarita_sim_dynamics::{
    DynError, HorizonLimits, HorizonStatus, HybridGrid, HybridStepper, LeafSystem, Simulation, Solver, SystemId,
};

const Y0: f64 = 0.05;

fn solvers() -> [Solver; 3] {
    [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5()]
}

fn ball(y0: f64) -> Result<(Simulation, SystemId), DynError> {
    let mut sim = Simulation::new();
    let id = sim.model_mut().insert_leaf(LeafSystem::new(|d| Ball::build(y0, d)));
    sim.model_mut().leaf_mut(id)?.add_break_smaller("y", 0.0)?;
    sim.model_mut().add_root(id, Some("ball"))?;
    Ok((sim, id))
}

#[test]
fn threshold_crossing_lands_on_the_reference_step() -> Result<(), DynError> {
    // Reference: Swift's run loop with RK4 at dt = 1 µs halts at the first observation with y < 0.
    let (mut reference, _) = ball(Y0)?;
    reference.simulate(1.0, 1e-6, Solver::rk4())?;
    let reference_micros = (reference.time() * 1e6).round() as i64;
    let exact = (2.0 * Y0 / Ball::G).sqrt() * 1e6;
    assert_eq!(
        reference_micros,
        exact.ceil() as i64,
        "the reference agrees with the closed form"
    );
    for solver in solvers() {
        let (mut sim, id) = ball(Y0)?;
        let grid = HybridGrid::new(0, 10_000)?;
        let model = sim.begin_hybrid_run(0, grid)?;
        let mut stepper = HybridStepper::new(solver, 0.01);
        sim.observe_sample(&model, 0, grid)?;
        let mut last = 0;
        let c = sim.integrate_hybrid_horizon(&model, 0, 1_000_000, grid, &mut stepper, &mut last)?;
        let c = c.ok_or_else(|| DynError::InvalidConfiguration(format!("{}: no crossing", solver.name())))?;
        assert_eq!(c.micros, reference_micros, "{}", solver.name());
        assert_eq!((c.system_path.as_str(), c.variable.as_str()), ("ball", "y"));
        assert!(!c.is_greater && c.threshold == 0.0);
        assert_eq!(sim.time(), c.micros as f64 / 1e6, "synchronised at the crossing");
        assert!(sim.model().leaf(id)?.states.get_scalar("y")? < 0.0);
        assert_eq!(last, 10, "samples 1..=10 observed inside the horizon");
    }
    Ok(())
}

#[test]
fn bouncing_ball_bounces_on_time_through_the_boundary_loop() -> Result<(), DynError> {
    let e = 0.8;
    for solver in solvers() {
        let (mut sim, id) = ball(Y0)?;
        let grid = HybridGrid::new(0, 10_000)?;
        let model = sim.begin_hybrid_run(0, grid)?;
        let mut stepper = HybridStepper::new(solver, 0.01);
        let mut last = -1;
        let run = boundary_loop(&mut sim, &model, grid, &mut stepper, &mut last, 0, 400_000, |sim, _| {
            let d = sim.model_mut().leaf_mut(id)?;
            let v = d.states.get_scalar("v")?;
            d.states.set_scalar("y", 0.0)?;
            d.states.set_scalar("v", -e * v)
        })?;
        assert_eq!(run.reached, 400_000);
        // Closed form: first impact at t1 = √(2 y0 / g), then every 2 e^n v1 / g.
        let t1 = (2.0 * Y0 / Ball::G).sqrt();
        let mut impacts = vec![t1];
        let mut v = Ball::G * t1;
        while impacts.len() < 3 {
            v *= e;
            impacts.push(impacts[impacts.len() - 1] + 2.0 * v / Ball::G);
        }
        assert!(
            run.crossings.len() >= 3,
            "{}: {} bounces",
            solver.name(),
            run.crossings.len()
        );
        for (c, t) in run.crossings.iter().zip(&impacts) {
            let off = c.micros as f64 - t * 1e6;
            assert!(
                (0.0..=3.0).contains(&off),
                "{}: bounce at {} µs, closed form {t}",
                solver.name(),
                c.micros
            );
        }
        assert_eq!(last, 40, "every grid sample observed once");
        assert_eq!(sim.model().results(id)?.len(), 41, "every grid sample stored once");
    }
    Ok(())
}

#[test]
fn zero_length_horizon_only_synchronises() -> Result<(), DynError> {
    let (mut sim, id) = ball(Y0)?;
    sim.model_mut().store(id, "y")?;
    let grid = HybridGrid::new(0, 10_000)?;
    let model = sim.begin_hybrid_run(25_000, grid)?;
    sim.propagate_outputs(&model, 25_000, grid)?;
    let before = sim.snapshot()?;
    let mut stepper = HybridStepper::new(Solver::dormand_prince5(), 0.01);
    let mut horizon = sim.begin_horizon(&model, 25_000, 25_000, grid)?;
    let mut last = -1;
    let status = sim.advance_horizon(&model, &mut horizon, &mut stepper, &mut last, HorizonLimits::default())?;
    assert_eq!(status, HorizonStatus::Reached { micros: 25_000 });
    assert!(horizon.is_done() && last == -1);
    assert_eq!(sim.time(), 0.025);
    assert_eq!(
        sim.snapshot()?.systems,
        before.systems,
        "states, outputs and stores as they were"
    );
    assert_eq!(stepper, HybridStepper::new(Solver::dormand_prince5(), 0.01));
    let again = sim.advance_horizon(&model, &mut horizon, &mut stepper, &mut last, HorizonLimits::default());
    assert!(
        matches!(again, Err(DynError::InvalidConfiguration(_))),
        "a finished horizon does not run again"
    );
    Ok(())
}

#[test]
fn horizon_in_the_past_is_a_typed_error() -> Result<(), DynError> {
    let (mut sim, _) = ball(Y0)?;
    let grid = HybridGrid::new(0, 10_000)?;
    let model = sim.begin_hybrid_run(0, grid)?;
    let r = sim.begin_horizon(&model, 100, 50, grid);
    assert!(matches!(
        r,
        Err(DynError::HorizonInPast {
            start_micros: 100,
            end_micros: 50,
            ..
        })
    ));
    let mut stepper = HybridStepper::new(Solver::rk4(), 0.01);
    sim.integrate_hybrid_horizon(&model, 0, 30_000, grid, &mut stepper, &mut -1)?;
    let r = sim.begin_horizon(&model, 10_000, 20_000, grid);
    assert!(
        matches!(r, Err(DynError::HorizonInPast { now_seconds, .. }) if now_seconds == 0.03),
        "an end before the current time"
    );
    Ok(())
}

/// Everything the replay must reproduce: final states, time, step size, last sample, stored series.
fn trace(sim: &Simulation, id: SystemId, stepper: &HybridStepper, last: i64) -> Result<Vec<u64>, DynError> {
    let m = sim.model();
    let mut v: Vec<u64> = vec![sim.time().to_bits(), stepper.step_size().to_bits(), last as u64];
    for name in ["x", "y"] {
        v.push(m.leaf(id)?.states.get_scalar(name)?.to_bits());
        v.extend(m.results(id)?.series(name)?.iter().map(|x| x.to_bits()));
    }
    v.extend(m.results(id)?.times().iter().map(|x| x.to_bits()));
    Ok(v)
}

/// Runs the horizon to its end from wherever `h` is.
fn finish(
    sim: &mut Simulation,
    model: &sarita_sim_dynamics::HybridModel,
    h: &mut sarita_sim_dynamics::Horizon,
    stepper: &mut HybridStepper,
    last: &mut i64,
) -> Result<HorizonStatus, DynError> {
    loop {
        let limits = HorizonLimits {
            pause_at_samples: true,
            max_steps: Some(3),
        };
        match sim.advance_horizon(model, h, stepper, last, limits)? {
            HorizonStatus::Sampled { .. } | HorizonStatus::Suspended { .. } => continue,
            done => return Ok(done),
        }
    }
}

#[test]
fn snapshot_mid_horizon_then_replay_is_exact() -> Result<(), DynError> {
    for solver in solvers() {
        for pause_at_samples in [false, true] {
            let mut sim = Simulation::new();
            let id = sim.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
            sim.model_mut().store_all(id)?;
            sim.model_mut().leaf_mut(id)?.add_break_greater("x", 2.0)?; // crosses late in the horizon
            sim.model_mut().add_root(id, Some("vdp"))?;
            let grid = HybridGrid::new(0, 100_000)?;
            let model = sim.begin_hybrid_run(0, grid)?;
            sim.observe_sample(&model, 0, grid)?;
            let (mut stepper, mut last) = (HybridStepper::new(solver, 0.1), 0);
            let mut h = sim.begin_horizon(&model, 0, 10_000_000, grid)?;
            let limits = HorizonLimits {
                pause_at_samples,
                max_steps: if pause_at_samples { None } else { Some(7) },
            };
            for _ in 0..2 {
                let s = sim.advance_horizon(&model, &mut h, &mut stepper, &mut last, limits)?;
                assert!(matches!(
                    s,
                    HorizonStatus::Sampled { .. } | HorizonStatus::Suspended { .. }
                ));
            }
            let (snap, h_mid, stepper_mid, last_mid) = (sim.snapshot()?, h.clone(), stepper, last);
            let first = finish(&mut sim, &model, &mut h, &mut stepper, &mut last)?;
            let expected = trace(&sim, id, &stepper, last)?;
            sim.restore(&snap)?;
            let (mut h, mut stepper, mut last) = (h_mid, stepper_mid, last_mid);
            let second = finish(&mut sim, &model, &mut h, &mut stepper, &mut last)?;
            let case = format!("{} pause_at_samples={pause_at_samples}", solver.name());
            assert!(matches!(first, HorizonStatus::Crossing(_)), "{case}: {first:?}");
            assert_eq!(first, second, "{case}");
            assert_eq!(trace(&sim, id, &stepper, last)?, expected, "{case}");
        }
    }
    Ok(())
}

#[test]
fn stopping_at_a_sample_ends_the_horizon_there() -> Result<(), DynError> {
    let (mut sim, id) = ball(1.0)?;
    let grid = HybridGrid::new(0, 10_000)?;
    let model = sim.begin_hybrid_run(0, grid)?;
    let (mut stepper, mut last) = (HybridStepper::new(Solver::cash_karp(), 0.01), -1);
    let mut h = sim.begin_horizon(&model, 0, 100_000, grid)?;
    let not_paused = sim.stop_horizon_at_sample(&model, &mut h);
    assert!(matches!(not_paused, Err(DynError::InvalidConfiguration(_))));
    let pause = HorizonLimits {
        pause_at_samples: true,
        max_steps: None,
    };
    assert_eq!(
        sim.advance_horizon(&model, &mut h, &mut stepper, &mut last, pause)?,
        HorizonStatus::Sampled { micros: 10_000, k: 1 }
    );
    assert_eq!(sim.stop_horizon_at_sample(&model, &mut h)?, 10_000);
    assert!(h.is_done() && sim.time() == 0.01 && last == 1);
    let y = sim.model().leaf(id)?.states.get_scalar("y")?;
    assert!(
        (y - (1.0 - 0.5 * Ball::G * 1e-4)).abs() < 1e-12,
        "states synchronised at the sample: {y}"
    );
    let budget = HorizonLimits {
        pause_at_samples: false,
        max_steps: Some(0),
    };
    let mut h = sim.begin_horizon(&model, 10_000, 20_000, grid)?;
    let s = sim.advance_horizon(&model, &mut h, &mut stepper, &mut last, budget)?;
    assert_eq!(
        s,
        HorizonStatus::Suspended { seconds: 0.01 },
        "a zero budget stops before the first step"
    );
    Ok(())
}
