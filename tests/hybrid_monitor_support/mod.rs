// Copyright (c) 2026 the Sarita project authors

//! The kicked oscillator of the Swift reference's `OnlineStepPropertyTests` (`KickedOscillator`, `OscillatorState`)
//! with a `HybridTraceMonitor` lent to its runs, for the online step-property and monitor-scrub tests.

#![allow(dead_code)]

pub mod pid;

use sarita_sim::hybrid::sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, SystemId};
use sarita_sim::hybrid::{
    HybridContext, HybridError, HybridHandler, HybridRunRequest, HybridRunSummary, HybridSimulation,
};
use sarita_sim::verification::{
    HybridMonitorError, HybridProjection, HybridTraceMonitor, MonitorStep, StepProperty,
    TemporalFormula, Tolerance, TraceMonitor,
};
use sarita_sim::{
    ChoiceError, ChoiceOracle, ChoicePoint, FutureEventList, Scheduled, SimEvent, SimulationClock,
    VirtualTime, Xoshiro256StarStar,
};
use thiserror::Error;

/// The model's own errors.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ModelError {
    #[error(transparent)]
    Dyn(#[from] DynError),
    #[error(transparent)]
    Choice(#[from] ChoiceError),
}

pub type RunError = HybridError<HybridMonitorError<ModelError>>;

pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("small")
}

pub fn secs(n: u64) -> VirtualTime {
    VirtualTime::from_secs(n).expect("small")
}

/// What the monitor sees of a `MassSpringDamper` (Swift `OscillatorState`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OscillatorState {
    pub x1: f64,
    pub x2: f64,
    /// Spring plus kinetic energy `½k·x1² + ½m·x2²` (J), non-increasing for a passive system.
    pub energy: f64,
}

/// Reads an [`OscillatorState`] from the plant.
#[derive(Debug, Clone, Copy)]
pub struct OscillatorProjection {
    pub plant: SystemId,
}

impl HybridProjection for OscillatorProjection {
    type State = OscillatorState;

    fn project(&self, simulation: &Simulation) -> OscillatorState {
        let leaf = simulation.model().leaf(self.plant).expect("the plant");
        let read = |set: &sarita_sim::hybrid::sarita_sim_dynamics::VariableSet, name: &str| {
            set.get_scalar(name).expect("a scalar")
        };
        let (x1, x2) = (read(&leaf.states, "x1"), read(&leaf.states, "x2"));
        let (k, m) = (read(&leaf.inputs, "k"), read(&leaf.inputs, "m"));
        OscillatorState {
            x1,
            x2,
            energy: 0.5 * k * x1 * x1 + 0.5 * m * x2 * x2,
        }
    }
}

/// The "tick" handler: every second, with `kick_probability`, multiplies both states by 1.5 (an injected energy
/// gain) when a Bernoulli choice comes out true; schedules the next tick.
pub struct KickHandler {
    pub plant: SystemId,
    pub kick_probability: Option<f64>,
}

impl HybridHandler<HybridMonitorError<ModelError>> for KickHandler {
    fn on_event(
        &mut self,
        _event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), HybridMonitorError<ModelError>> {
        let model = |e: ModelError| HybridMonitorError::Model(e);
        if let Some(p) = self.kick_probability {
            let kick = ctx
                .choose_bernoulli(&ChoicePoint::custom("kick"), p)
                .map_err(|e| model(e.into()))?;
            if kick {
                let leaf = ctx
                    .simulation_mut()
                    .model_mut()
                    .leaf_mut(self.plant)
                    .map_err(|e| model(e.into()))?;
                for name in ["x1", "x2"] {
                    let x = leaf.states.get_scalar(name).map_err(|e| model(e.into()))?;
                    leaf.states
                        .set_scalar(name, 1.5 * x)
                        .map_err(|e| model(e.into()))?;
                }
            }
        }
        ctx.schedule_tag(secs(1), "tick");
        Ok(())
    }
}

/// Swift `KickedOscillator`: a `MassSpringDamper` (`m = 100, k = 50, b = 1, x1(0) = 1`: E₀ = 25 J) on a bridge
/// with a tick every second. The energy step property's tolerance defaults to `FromSolver(solver, 4·E₀)`.
pub struct KickedOscillator<O> {
    pub plant: SystemId,
    pub hybrid: HybridSimulation,
    pub handler: KickHandler,
    pub observer: HybridTraceMonitor<OscillatorProjection>,
    pub oracle: O,
}

/// The options of [`KickedOscillator::new`] (Swift's init parameters).
pub struct Options {
    pub kick_probability: Option<f64>,
    pub damping: f64,
    pub tolerance: Option<Tolerance>,
    pub stop_on_violation: bool,
    pub keeps_trace: bool,
    pub bounded_formulas: Vec<(String, TemporalFormula<OscillatorState>)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            kick_probability: None,
            damping: 1.0,
            tolerance: None,
            stop_on_violation: true,
            keeps_trace: false,
            bounded_formulas: Vec::new(),
        }
    }
}

/// A plain generator as "no oracle" (no kicks, so it never draws).
pub fn no_oracle() -> Xoshiro256StarStar {
    Xoshiro256StarStar::new(0)
}

pub fn oscillator(damping: f64) -> (Simulation, SystemId) {
    let mut sim = Simulation::new();
    let plant = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut()
        .add_root(plant, Some("plant"))
        .expect("root");
    sim.model_mut()
        .leaf_mut(plant)
        .expect("leaf")
        .inputs
        .set_scalar("b", damping)
        .expect("b");
    (sim, plant)
}

impl<O: ChoiceOracle> KickedOscillator<O> {
    pub fn new(solver: Solver, oracle: O, options: Options) -> Self {
        let (sim, plant) = oscillator(options.damping);
        let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
        hybrid
            .fel_mut()
            .schedule(secs(1), 0, SimEvent::tagged("tick"));
        let tolerance = options.tolerance.unwrap_or(Tolerance::FromSolver {
            solver: solver.into(),
            scale: 4.0 * 25.0,
        });
        let dissipation: StepProperty<OscillatorState, MonitorStep> =
            StepProperty::non_increasing("energy", tolerance, |s: &OscillatorState| s.energy)
                .with_unit("J");
        let monitor = TraceMonitor::new(
            Vec::new(),
            vec![dissipation],
            options.bounded_formulas,
            options.stop_on_violation,
        )
        .expect("bounded");
        Self {
            plant,
            hybrid,
            handler: KickHandler {
                plant,
                kick_probability: options.kick_probability,
            },
            observer: HybridTraceMonitor::new(
                monitor,
                OscillatorProjection { plant },
                options.keeps_trace,
            ),
            oracle,
        }
    }

    /// A run to `until` sampled every 10 ms, with keyframes if asked.
    pub fn run(
        &mut self,
        solver: Solver,
        until: VirtualTime,
        keyframes: Option<VirtualTime>,
    ) -> Result<HybridRunSummary, RunError> {
        let mut request = HybridRunRequest::new(until, ms(10)).with_solver(solver);
        request.keyframe_interval = keyframes;
        let status = self.hybrid.run(
            &request,
            &mut self.oracle,
            &mut self.handler,
            Some(&mut self.observer),
        )?;
        Ok(*status.finished().expect("finished"))
    }

    /// A scrub to `target` with the monitor lent.
    pub fn scrub(&mut self, target: VirtualTime) -> Result<HybridRunSummary, RunError> {
        let status = self.hybrid.scrub(
            target,
            None,
            &mut self.oracle,
            &mut self.handler,
            Some(&mut self.observer),
        )?;
        Ok(*status.finished().expect("finished"))
    }
}

/// Independent reference: the tick of the first kick, from the generator alone (each tick draws one `next_f64`
/// and kicks when it is below `p`; nothing else draws).
pub fn first_kick(seed: u64, p: f64) -> u64 {
    let mut generator = Xoshiro256StarStar::new(seed);
    let mut tick = 1;
    while generator.next_f64() >= p {
        tick += 1;
    }
    tick
}

/// `x1(t)` of the default `MassSpringDamper` (closed form).
pub fn exact_x1(t: f64) -> f64 {
    let zeta = 1.0 / (2.0 * (100.0_f64 * 50.0).sqrt());
    let omega0 = (50.0_f64 / 100.0).sqrt();
    let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
    (-zeta * omega0 * t).exp()
        * ((omega_d * t).cos() + zeta * omega0 / omega_d * (omega_d * t).sin())
}

pub fn solvers() -> [Solver; 3] {
    [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
    ]
}
