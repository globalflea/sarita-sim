// Copyright (c) 2026 the Sarita project authors

//! A trace monitor watching a hybrid run
//! (feature `hybrid`): lent to the bridge as its observer, it projects the model to the state to check
//! at every observation, feeds the monitor, asks the run to stop at a violation if the monitor says so, keeps the
//! monitor (and the trace length) at every keyframe and goes back to it when a scrub restores that keyframe.

use super::evaluator::TraceError;
use super::monitor::{MonitorState, TraceMonitor, TraceMonitorError};
use super::step::SolverErrorModel;
use super::verdict::TraceSample;
use crate::hybrid::HybridRunObserver;
use crate::hybrid::sarita_sim_dynamics::{Simulation, Solver, SolverKind};
use crate::observation::SimObservation;
use crate::time::VirtualTime;
use std::collections::BTreeMap;
use thiserror::Error;

/// Reads the state to check from the model (Swift's `project` closure, here a type so it can be data). It must not
/// change the model, and must read the same state from the same model.
pub trait HybridProjection {
    /// What the properties are checked on.
    type State;

    /// The state of `simulation` now.
    fn project(&self, simulation: &Simulation) -> Self::State;
}

/// Errors of a run watched by a [`HybridTraceMonitor`]: the model's own (its handlers'), and the monitor's. A
/// ready-made error type for the bridge's `E`; any `E` with the two `From` conversions works.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum HybridMonitorError<E> {
    /// A handler failed.
    #[error("model: {0}")]
    Model(E),
    /// The monitor could not rewind (`NoKeyframeState`) or was given an unbounded formula.
    #[error(transparent)]
    Monitor(#[from] TraceMonitorError),
    /// An observation went back in time.
    #[error(transparent)]
    Trace(#[from] TraceError),
}

impl From<Solver> for SolverErrorModel {
    /// RK4 is order 4; the adaptive solvers carry their error targets (Swift `Tolerance.fromSolver`).
    fn from(solver: Solver) -> Self {
        match solver.kind {
            SolverKind::Rk4 => Self::FixedStepOrder4,
            SolverKind::Ck54 | SolverKind::Dp5 => Self::Adaptive {
                absolute_error: solver.absolute_error,
                relative_error: solver.relative_error,
            },
        }
    }
}

/// A [`TraceMonitor`] watching a hybrid run (Swift `HybridTraceMonitor`): pass it to `HybridSimulation::run` and
/// `scrub` as the observer. Observations come after each event, each discrete step and at each sample; witnesses
/// carry the run's choice index, so the seed and that prefix of the choice log replay to the violation.
///
/// It keeps the monitor's state and the trace length at every keyframe captured while it watches; a scrub first
/// asks [`HybridRunObserver::can_rewind`] (refused with `NoKeyframeState` when nothing was kept for the keyframe,
/// before anything changes), then rewinds it and drops what it kept for later keyframes, so after scrubbing back and
/// running on its reports, witnesses and trace equal those of a run that was never scrubbed. Lend it before the
/// first keyframe it should be able to rewind to.
#[derive(Debug, Clone)]
pub struct HybridTraceMonitor<P: HybridProjection> {
    monitor: TraceMonitor<P::State>,
    projection: P,
    keeps_trace: bool,
    trace: Vec<TraceSample<P::State>>,
    kept: BTreeMap<VirtualTime, (MonitorState<P::State>, usize)>,
}

impl<P: HybridProjection> HybridTraceMonitor<P> {
    /// Watches with `monitor`, reading states with `projection`; keeps every observation in
    /// [`HybridTraceMonitor::trace`] if `keeps_trace` (for an offline pass afterwards).
    #[must_use]
    pub fn new(monitor: TraceMonitor<P::State>, projection: P, keeps_trace: bool) -> Self {
        Self {
            monitor,
            projection,
            keeps_trace,
            trace: Vec::new(),
            kept: BTreeMap::new(),
        }
    }

    /// The monitor.
    #[must_use]
    pub fn monitor(&self) -> &TraceMonitor<P::State> {
        &self.monitor
    }

    /// The projection.
    #[must_use]
    pub fn projection(&self) -> &P {
        &self.projection
    }

    /// Every observation in order, if it keeps the trace.
    #[must_use]
    pub fn trace(&self) -> &[TraceSample<P::State>] {
        &self.trace
    }

    /// Whether it keeps the trace.
    #[must_use]
    pub fn keeps_trace(&self) -> bool {
        self.keeps_trace
    }

    /// The keyframe times a state is kept for, in order.
    pub fn kept_keyframes(&self) -> impl Iterator<Item = VirtualTime> + '_ {
        self.kept.keys().copied()
    }

    /// The monitor and the trace, giving the adapter up.
    #[must_use]
    pub fn into_parts(self) -> (TraceMonitor<P::State>, Vec<TraceSample<P::State>>) {
        (self.monitor, self.trace)
    }
}

impl<P, E> HybridRunObserver<E> for HybridTraceMonitor<P>
where
    P: HybridProjection,
    P::State: Clone,
    E: From<TraceError> + From<TraceMonitorError>,
{
    /// Projects, checks and (if it keeps the trace) records the state; `true` asks the run to stop. A sample the
    /// monitor refuses (time going back) is not recorded.
    fn observe(
        &mut self,
        observation: &SimObservation,
        simulation: &Simulation,
    ) -> Result<bool, E> {
        let state = self.projection.project(simulation);
        let sample = self.keeps_trace.then(|| TraceSample {
            time: observation.time,
            state: state.clone(),
            choice_index: observation.choice_index,
        });
        let stop = self.monitor.observe(observation, state)?;
        self.trace.extend(sample);
        Ok(stop)
    }

    fn keyframe_captured(&mut self, time: VirtualTime) {
        self.kept
            .insert(time, (self.monitor.save(), self.trace.len()));
    }

    fn can_rewind(&self, time: VirtualTime) -> Result<(), E> {
        if self.kept.contains_key(&time) {
            Ok(())
        } else {
            Err(TraceMonitorError::NoKeyframeState { at: time }.into())
        }
    }

    fn rewound(&mut self, time: VirtualTime) -> Result<(), E> {
        let (state, length) = self
            .kept
            .get(&time)
            .cloned()
            .ok_or(TraceMonitorError::NoKeyframeState { at: time })?;
        self.monitor.restore(state)?;
        self.trace.truncate(length);
        self.kept.retain(|kept, _| *kept <= time);
        Ok(())
    }
}
