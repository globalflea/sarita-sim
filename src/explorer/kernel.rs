// Copyright (c) 2026 the Sarita project authors

//! Exploring a model built on the event list (Swift `ExplorationScenario.devs` and `DEVSExplorationModel`): each
//! run builds the model afresh, pops every event due up to a time (choosing ties through the oracle if asked),
//! moves the clock, runs the handler and observes the state with a monitor, stopping at the first violation.

use super::properties::{ExplorationProperties, MonitoredRun, ScenarioViolation};
use super::scenario::{Scenario, ScenarioRun};
use crate::choice::{ChoiceError, ChoiceOracle};
use crate::clock::SimulationClock;
use crate::error::SimError;
use crate::event::Scheduled;
use crate::fel::FutureEventList;
use crate::observation::{SimObservation, SimObservationPoint};
use crate::time::VirtualTime;
use crate::verification::{TraceError, TraceMonitorError, TraceSample};
use std::marker::PhantomData;
use thiserror::Error;

/// A model driven by a [`FutureEventList`]: what each event does and what the properties see.
pub trait DevsModel {
    /// The events' payload.
    type Payload;
    /// What the properties are checked on, read after each event.
    type State: Clone;
    /// The model's own error.
    type Error;

    /// Handles `event`: changes the model, schedules on `fel`, decides and draws through `oracle` only.
    ///
    /// # Errors
    /// The model's error, which ends the run (an oracle error the model passes on included).
    fn handle(
        &mut self,
        event: &Scheduled<Self::Payload>,
        fel: &mut FutureEventList<Self::Payload>,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<(), Self::Error>;

    /// The state to check now.
    fn project(&self) -> Self::State;
}

/// A freshly built model for one explored run: the model, its event list with the initial events, and how to run.
#[derive(Debug, Clone)]
pub struct DevsExplorationModel<M: DevsModel> {
    /// The model.
    pub model: M,
    /// Its pending events.
    pub fel: FutureEventList<M::Payload>,
    /// Advanced to each event's time before its handler runs, if given.
    pub clock: Option<SimulationClock>,
    /// Events due up to this time (inclusive) run.
    pub until: VirtualTime,
    /// Pop with [`FutureEventList::pop_choosing_ties`], so tie orders are choice points (opt-in).
    pub choosing_ties: bool,
}

impl<M: DevsModel> DevsExplorationModel<M> {
    /// `model` with `fel`, run until `until`, without a clock, popping ties first in, first out.
    pub fn new(model: M, fel: FutureEventList<M::Payload>, until: VirtualTime) -> Self {
        Self {
            model,
            fel,
            clock: None,
            until,
            choosing_ties: false,
        }
    }
}

/// Errors of a kernel scenario's run. `E` is the model's error.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum KernelScenarioError<E> {
    /// Building the model or handling an event failed.
    #[error("the model failed: {0}")]
    Model(E),
    /// The oracle refused a tie-break.
    #[error(transparent)]
    Choice(#[from] ChoiceError),
    /// A property could not be monitored (an unbounded formula given as bounded).
    #[error(transparent)]
    Monitor(#[from] TraceMonitorError),
    /// Observations or the trace went back in time.
    #[error(transparent)]
    Trace(#[from] TraceError),
    /// The clock refused the event's time (an event due before the clock).
    #[error(transparent)]
    Clock(#[from] SimError),
}

/// A scenario over a DEVS event loop (Swift `ExplorationScenario.devs`). Each run builds the model with `build`,
/// then, while the next event is due at or before `until`: moves the clock to it (if there is one), pops it
/// (choosing ties through the oracle if asked), runs the handler, and observes the projected state at
/// [`SimObservationPoint::Event`] with a monitor for `properties`, stopping at the first violation; offline formulas
/// are then checked on the trace. The horizon is `until`, or the time the clock reached when it stopped short of
/// the next event (paused or capped; the event stays pending), or none when the monitor stopped the run.
pub struct DevsScenario<M: DevsModel, B> {
    /// The scenario's name, for reports.
    pub name: String,
    /// What a run must satisfy.
    pub properties: ExplorationProperties<M::State>,
    build: B,
    model: PhantomData<fn() -> M>,
}

impl<M, B> DevsScenario<M, B>
where
    M: DevsModel,
    B: FnMut() -> Result<DevsExplorationModel<M>, M::Error>,
{
    /// A scenario named `name` checking `properties` on models made by `build`.
    pub fn new(
        name: impl Into<String>,
        properties: ExplorationProperties<M::State>,
        build: B,
    ) -> Self {
        Self {
            name: name.into(),
            properties,
            build,
            model: PhantomData,
        }
    }

    /// One run with `oracle`, its first failure in `violation`.
    ///
    /// # Errors
    /// [`KernelScenarioError`]: the model's, the oracle's, the monitor's or the clock's.
    pub fn run_once(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<MonitoredRun<M::State>, KernelScenarioError<M::Error>> {
        let mut built = (self.build)().map_err(KernelScenarioError::Model)?;
        let mut monitor = self.properties.make_monitor()?;
        let keep_trace = self.properties.needs_trace();
        let mut run = MonitoredRun {
            horizon: Some(built.until),
            ..MonitoredRun::default()
        };
        while let Some(due) = built.fel.next_due().filter(|due| *due <= built.until) {
            if let Some(clock) = &mut built.clock {
                let reached = advance(clock, due)?;
                if reached != due {
                    run.horizon = Some(reached);
                    break;
                }
            }
            let popped = if built.choosing_ties {
                built.fel.pop_choosing_ties(oracle)?
            } else {
                built.fel.pop()
            };
            let Some(event) = popped else { break };
            built
                .model
                .handle(&event, &mut built.fel, oracle)
                .map_err(KernelScenarioError::Model)?;
            let state = built.model.project();
            let choice_index = oracle.choice_index();
            let point = SimObservationPoint::Event {
                sequence: event.sequence,
            };
            let observation = SimObservation::new(point, event.time, choice_index);
            if keep_trace {
                run.trace.push(TraceSample {
                    time: event.time,
                    state: state.clone(),
                    choice_index,
                });
            }
            if monitor.observe(&observation, state)? {
                run.horizon = None;
                break;
            }
        }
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

/// Moves `clock` to `due` and returns the time reached: `due`, or earlier when the clock is paused or capped. An
/// event due before the clock is `NonMonotonicTime`, never a silent rewind.
fn advance(clock: &mut SimulationClock, due: VirtualTime) -> Result<VirtualTime, SimError> {
    if clock.is_paused() {
        return Ok(clock.now());
    }
    clock.advance_to(due)
}

impl<M, B> Scenario for DevsScenario<M, B>
where
    M: DevsModel,
    B: FnMut() -> Result<DevsExplorationModel<M>, M::Error>,
{
    type Output = MonitoredRun<M::State>;
    type Error = KernelScenarioError<M::Error>;

    fn run(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<ScenarioRun<Self::Output>, Self::Error> {
        let run = self.run_once(oracle)?;
        let failure = run.violation.as_ref().map(ScenarioViolation::failure);
        Ok(ScenarioRun {
            output: run,
            failure,
        })
    }
}
