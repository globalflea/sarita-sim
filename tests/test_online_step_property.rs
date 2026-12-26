// Copyright (c) 2026 the Sarita project authors

//! Online step properties on a hybrid run (`HybridTraceMonitor`), the Swift reference's
//! `OnlineStepPropertyTests` with Swift's expected values. Swift's parameterised tests run here as
//! loops over the same arguments.
//!
//! | Swift test (file)                                         | Rust test                                              |
//! | :-------------------------------------------------------- | :----------------------------------------------------- |
//! | `dissipationHolds` (OnlineStepPropertyTests), 3 × 2 cases | `energy_dissipation_holds_under_every_solver_damped_and_undamped` |
//! | `exactToleranceFalseAlarms` (OnlineStepPropertyTests)     | `exact_tolerance_raises_false_alarms_under_the_adaptive_solvers` |
//! | `energyGainStopsAndReplays` (OnlineStepPropertyTests)     | `an_energy_gain_stops_the_run_and_its_choice_prefix_replays_it` |
//! | `stopsInsideHorizon` (OnlineStepPropertyTests)            | `an_invariant_violated_inside_a_horizon_stops_the_run_at_that_sample` |

#![cfg(feature = "hybrid")]

mod hybrid_monitor_support;

use hybrid_monitor_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{Solver, SolverKind};
use sarita_sim::hybrid::{HybridRunRequest, HybridSimulation, NoHandler};
use sarita_sim::verification::{
    HybridMonitorError, HybridTraceMonitor, Scope, SimProperty, Tolerance, TraceMonitor, Verdict,
};
use sarita_sim::{
    ChoiceLog, FutureEventList, RecordingOracle, ReplayOracle, SimulationClock, Xoshiro256StarStar,
};

#[test]
fn energy_dissipation_holds_under_every_solver_damped_and_undamped() {
    for solver in solvers() {
        for damping in [1.0, 0.0] {
            let options = Options {
                damping,
                ..Options::default()
            };
            let mut model = KickedOscillator::new(solver, no_oracle(), options);
            let summary = model.run(solver, secs(20), None).unwrap();
            assert_eq!(summary.reached, secs(20));
            assert!(!summary.stopped_by_observer);
            // 2 001 samples and 20 ticks.
            assert_eq!(model.observer.monitor().observation_count(), 2_021);
            let reports = model.observer.monitor().finish().unwrap();
            let Verdict::Satisfied { margin, scope } = reports[0].verdict else {
                panic!("{}, b = {damping}: {:?}", solver.name(), reports[0].verdict);
            };
            assert_eq!(scope, Scope::WithinTrace);
            assert!(margin >= 0.0, "{}: margin {margin}", solver.name());
        }
    }
}

#[test]
fn exact_tolerance_raises_false_alarms_under_the_adaptive_solvers() {
    for solver in solvers() {
        let options = Options {
            damping: 0.0,
            tolerance: Some(Tolerance::Exact),
            ..Options::default()
        };
        let mut model = KickedOscillator::new(solver, no_oracle(), options);
        let summary = model.run(solver, secs(20), None).unwrap();
        // RK4 dissipates, so it passes.
        assert_eq!(
            summary.stopped_by_observer,
            solver.kind != SolverKind::Rk4,
            "{}",
            solver.name()
        );
    }
}

#[test]
fn an_energy_gain_stops_the_run_and_its_choice_prefix_replays_it() {
    let (seed, p) = (42, 0.3);
    let kick = first_kick(seed, p);
    for solver in solvers() {
        let options = || Options {
            kick_probability: Some(p),
            ..Options::default()
        };
        let mut model = KickedOscillator::new(solver, RecordingOracle::seeded(seed), options());
        let summary = model.run(solver, secs(30), None).unwrap();
        assert!(summary.stopped_by_observer && !summary.stopped_by_handler);
        assert_eq!(summary.reached, secs(kick));
        let (property, witness) = model
            .observer
            .monitor()
            .first_violation()
            .expect("a violation");
        assert_eq!(property, "energy");
        assert_eq!(witness.time, secs(kick));
        // One logged choice per tick up to and including the kick.
        assert_eq!(witness.choice_index, Some(kick as usize));
        assert!(
            witness.margin < -20.0,
            "E grows by 1.25·E: {}",
            witness.margin
        );
        assert!(witness.explanation.contains("step property 'energy' fails"));
        let state = *model
            .observer
            .monitor()
            .first_violation_state()
            .expect("its state");

        let recorded = model.oracle.log();
        let prefix = ChoiceLog {
            entries: recorded.entries[..kick as usize].to_vec(),
            ..recorded.clone()
        };
        let replay_oracle = ReplayOracle::new(prefix).unwrap();
        let mut replay = KickedOscillator::new(solver, replay_oracle, options());
        let replayed = replay.run(solver, secs(30), None).unwrap();
        let (_, again) = replay.observer.monitor().first_violation().expect("again");
        assert_eq!(replayed.reached, summary.reached);
        assert_eq!((again.index, again.time), (witness.index, witness.time));
        assert_eq!(
            replay.observer.monitor().first_violation_state(),
            Some(&state)
        );
        assert_eq!(again.margin.to_bits(), witness.margin.to_bits());
        assert!(replay.oracle.is_complete());
    }
}

#[test]
fn an_invariant_violated_inside_a_horizon_stops_the_run_at_that_sample() {
    let (sim, plant) = oscillator(1.0);
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    let low = SimProperty::at_least("x1 ≥ -0.5", -0.5, |s: &OscillatorState| s.x1).with_unit("m");
    let monitor = TraceMonitor::new(vec![low], Vec::new(), Vec::new(), true).unwrap();
    let mut observer = HybridTraceMonitor::new(monitor, OscillatorProjection { plant }, true);
    // No events: one horizon spans the whole run, so the stop must come from inside it.
    let request = HybridRunRequest::new(secs(10), ms(10));
    let status = hybrid
        .run::<HybridMonitorError<ModelError>>(
            &request,
            &mut Xoshiro256StarStar::new(1),
            &mut NoHandler,
            Some(&mut observer),
        )
        .unwrap();
    let summary = status.finished().expect("finished");

    let expected = (0..=1_000)
        .find(|k| exact_x1(*k as f64 * 0.01) < -0.5)
        .expect("x1 goes below -0.5");
    assert!(summary.stopped_by_observer);
    assert_eq!(summary.reached, ms(expected * 10));
    let (_, witness) = observer.monitor().first_violation().expect("a witness");
    assert_eq!(witness.index, expected as usize);
    let exact = exact_x1(expected as f64 * 0.01) + 0.5;
    assert!(
        (witness.margin - exact).abs() <= 1e-6,
        "{} vs {exact}",
        witness.margin
    );
    assert_eq!(observer.trace().len(), expected as usize + 1);
    assert_eq!(hybrid.clock().now(), summary.reached);
}

/// `Tolerance::FromSolver` takes the dynamics solver through `SolverErrorModel::from` (Swift `.fromSolver(solver,
/// scale:)`): RK4 scales with h⁴, the adaptive solvers with their error targets.
#[test]
fn the_solver_error_model_follows_the_solver() {
    use sarita_sim::verification::SolverErrorModel;
    assert_eq!(
        SolverErrorModel::from(Solver::rk4()),
        SolverErrorModel::FixedStepOrder4
    );
    assert_eq!(
        SolverErrorModel::from(Solver::cash_karp()),
        SolverErrorModel::Adaptive {
            absolute_error: 1e-10,
            relative_error: 1e-4
        }
    );
    let tolerance = Tolerance::FromSolver {
        solver: Solver::dormand_prince5().into(),
        scale: 100.0,
    };
    assert_eq!(tolerance.epsilon(0.01), 100.0 * (1e-10 + 1e-4));
}
