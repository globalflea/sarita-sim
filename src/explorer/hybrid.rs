// Copyright (c) 2026 the Sarita project authors

//! Exploring a hybrid model (feature `hybrid`; Swift `ExplorationScenario.hybrid` and `HybridExplorationModel`):
//! each run builds a fresh bridge, runs it with the exploring oracle lent to `run` and a [`HybridTraceMonitor`] for
//! the properties as its observer, in slices of a step budget so the explorer's stop check reaches into a long run.

use super::properties::{ExplorationProperties, MonitoredRun, ScenarioViolation};
use super::scenario::{Scenario, ScenarioRun};
use crate::choice::ChoiceOracle;
use crate::event::{Scheduled, SimEvent};
use crate::hybrid::sarita_sim_dynamics::Solver;
use crate::hybrid::{
    HybridContext, HybridError, HybridHandler, HybridRunRequest, HybridRunStatus, HybridSimulation,
};
use crate::time::VirtualTime;
use crate::verification::{
    HybridMonitorError, HybridProjection, HybridTraceMonitor, TraceError, TraceMonitorError,
};
use std::marker::PhantomData;
use thiserror::Error;

/// The default step budget of one slice of an explored hybrid run (handler steps plus integration attempts).
pub const DEFAULT_SLICE_STEPS: u64 = 10_000;

/// A freshly built hybrid model for one explored run (Swift `HybridExplorationModel`): the bridge with its initial
/// events scheduled, its handlers, how to read the state to check, and how far to run it.
pub struct HybridExplorationModel<H, P> {
    /// The bridge (model, clock, event list).
    pub simulation: HybridSimulation,
    /// The model's handlers, deciding and drawing through the context's oracle only.
    pub handler: H,
    /// Reads the state to check.
    pub projection: P,
    /// The run's end.
    pub until: VirtualTime,
    /// The sample grid's interval.
    pub sample_interval: VirtualTime,
    /// The solver (RK4 by default).
    pub solver: Solver,
}

impl<H, P> HybridExplorationModel<H, P> {
    /// `simulation` with `handler`, read by `projection`, run to `until` sampled every `sample_interval` with RK4.
    pub fn new(
        simulation: HybridSimulation,
        handler: H,
        projection: P,
        until: VirtualTime,
        sample_interval: VirtualTime,
    ) -> Self {
        Self {
            simulation,
            handler,
            projection,
            until,
            sample_interval,
            solver: Solver::rk4(),
        }
    }
}

/// Errors of a hybrid scenario's run. `E` is the model's error (building it, its handlers).
#[derive(Debug, Clone, PartialEq, Error)]
pub enum HybridScenarioError<E> {
    /// Building the model failed.
    #[error("building the model failed: {0}")]
    Build(E),
    /// A property could not be monitored (an unbounded formula given as bounded).
    #[error(transparent)]
    Monitor(#[from] TraceMonitorError),
    /// The offline evaluation failed.
    #[error(transparent)]
    Trace(#[from] TraceError),
    /// The bridge failed (a handler's error is `Run(HybridError::Handler(HybridMonitorError::Model(e)))`).
    #[error(transparent)]
    Run(#[from] HybridError<HybridMonitorError<E>>),
    /// The stop check abandoned the run ([`HybridScenario::run_once`] only; the explorer sees `Ok(None)`).
    #[error("the run was abandoned by the stop check")]
    Interrupted,
}

/// A scenario over a hybrid bridge (Swift `ExplorationScenario.hybrid`). Each run builds the model with `build`,
/// runs it to its end in slices of `slice_steps` (asking the stop check between slices), observed by a
/// [`HybridTraceMonitor`] for `properties` that stops the run at the first violation; offline formulas are then
/// checked on the trace. The horizon is the time the run reached (a handler's stop included), `None` when the
/// monitor stopped it; a paused clock ends the run where the bridge waits.
pub struct HybridScenario<H, P: HybridProjection, E, B> {
    /// The scenario's name, for reports.
    pub name: String,
    /// What a run must satisfy.
    pub properties: ExplorationProperties<P::State>,
    /// The step budget of one slice (at least 1).
    pub slice_steps: u64,
    build: B,
    model: PhantomData<fn() -> (H, E)>,
}

impl<H, P, E, B> HybridScenario<H, P, E, B>
where
    H: HybridHandler<E>,
    P: HybridProjection,
    P::State: Clone,
    B: FnMut() -> Result<HybridExplorationModel<H, P>, E>,
{
    /// A scenario named `name` checking `properties` on models made by `build`, in slices of
    /// [`DEFAULT_SLICE_STEPS`].
    pub fn new(
        name: impl Into<String>,
        properties: ExplorationProperties<P::State>,
        build: B,
    ) -> Self {
        Self {
            name: name.into(),
            properties,
            slice_steps: DEFAULT_SLICE_STEPS,
            build,
            model: PhantomData,
        }
    }

    /// One run with `oracle`, asking `interrupt` between slices; its first failure in `violation`.
    ///
    /// # Errors
    /// [`HybridScenarioError`]: building, monitoring, the bridge's, or `Interrupted` when `interrupt` said so.
    pub fn run_once(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
        interrupt: &mut dyn FnMut() -> bool,
    ) -> Result<MonitoredRun<P::State>, HybridScenarioError<E>> {
        let built = (self.build)().map_err(HybridScenarioError::Build)?;
        let HybridExplorationModel {
            mut simulation,
            mut handler,
            projection,
            until,
            sample_interval,
            solver,
        } = built;
        let monitor = self.properties.make_monitor()?;
        let mut observer =
            HybridTraceMonitor::new(monitor, projection, self.properties.needs_trace());
        let request = HybridRunRequest::new(until, sample_interval)
            .with_solver(solver)
            .with_max_steps(self.slice_steps.max(1));
        let mut handler = ModelErrors(&mut handler, PhantomData);
        let horizon = loop {
            match simulation.run(&request, oracle, &mut handler, Some(&mut observer))? {
                HybridRunStatus::Finished(summary) => {
                    break (!summary.stopped_by_observer).then_some(summary.reached);
                }
                HybridRunStatus::Paused { at } => break Some(at),
                HybridRunStatus::Suspended { .. } => {
                    if interrupt() {
                        return Err(HybridScenarioError::Interrupted);
                    }
                }
            }
        };
        let (monitor, trace) = observer.into_parts();
        let mut run = MonitoredRun {
            trace,
            horizon,
            violation: None,
        };
        run.violation = monitor
            .first_violation()
            .map(|(property, witness)| ScenarioViolation {
                property: property.to_owned(),
                witness: witness.clone(),
                state: monitor.first_violation_state().cloned(),
            });
        run.violation = self.properties.failure_of(&run)?;
        Ok(run)
    }
}

impl<H, P, E, B> Scenario for HybridScenario<H, P, E, B>
where
    H: HybridHandler<E>,
    P: HybridProjection,
    P::State: Clone,
    B: FnMut() -> Result<HybridExplorationModel<H, P>, E>,
{
    type Output = MonitoredRun<P::State>;
    type Error = HybridScenarioError<E>;

    fn run(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<ScenarioRun<Self::Output>, Self::Error> {
        let run = self.run_once(oracle, &mut || false)?;
        Ok(judged(run))
    }

    fn run_interruptible(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
        interrupt: &mut dyn FnMut() -> bool,
    ) -> Result<Option<ScenarioRun<Self::Output>>, Self::Error> {
        match self.run_once(oracle, interrupt) {
            Ok(run) => Ok(Some(judged(run))),
            Err(HybridScenarioError::Interrupted) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn judged<S>(run: MonitoredRun<S>) -> ScenarioRun<MonitoredRun<S>> {
    let failure = run.violation.as_ref().map(ScenarioViolation::failure);
    ScenarioRun {
        output: run,
        failure,
    }
}

/// The model's handlers with their errors wrapped for the bridge, whose observer is the monitor.
struct ModelErrors<'h, H, E>(&'h mut H, PhantomData<fn() -> E>);

impl<H: HybridHandler<E>, E> HybridHandler<HybridMonitorError<E>> for ModelErrors<'_, H, E> {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), HybridMonitorError<E>> {
        self.0
            .on_event(event, ctx)
            .map_err(HybridMonitorError::Model)
    }

    fn on_state_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), HybridMonitorError<E>> {
        self.0
            .on_state_event(event, ctx)
            .map_err(HybridMonitorError::Model)
    }

    fn on_discrete_step(
        &mut self,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), HybridMonitorError<E>> {
        self.0
            .on_discrete_step(ctx)
            .map_err(HybridMonitorError::Model)
    }
}
