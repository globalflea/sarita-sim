// Copyright (c) 2026 the Sarita project authors

//! A trace monitor for a run on the event list (Swift `DEVSTraceMonitor`): it observes the state after each event,
//! keeps what it learned at every keyframe, and goes back to it when a scrub restores that keyframe, so the scrub's
//! replay re-observes the events after it and running on gives the reports of a run that was never scrubbed.

use super::evaluator::TraceError;
use super::monitor::{MonitorReport, MonitorState, TraceMonitor, TraceMonitorError};
use crate::checkpoint::{
    OracleReplay, ReplayContext, ReplayError, ScrubError, ScrubResult, ScrubTargets,
    SimulationKeyframe, TimelineScrubber,
};
use crate::choice::ChoiceOracle;
use crate::event::Scheduled;
use crate::observation::{SimObservation, SimObservationPoint};
use crate::time::VirtualTime;
use serde::Serialize;
use std::collections::BTreeMap;
use thiserror::Error;

/// The monitor asked to stop at its first violation (Swift `TraceMonitorStop`); the full witness stays in the
/// monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceMonitorStop {
    /// The violated property.
    pub property: String,
    /// The witness's observation index.
    pub index: usize,
    /// The witness's time.
    pub time: VirtualTime,
    /// The witness's explanation.
    pub explanation: String,
}

/// Why a monitored event handler or a monitored scrub stopped. `E` is the event handler's own error.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum DevsMonitorError<E> {
    /// The event handler failed.
    #[error("event handler failed: {0}")]
    Handler(E),
    /// The observation went back in time.
    #[error(transparent)]
    Trace(#[from] TraceError),
    /// A violation with `stop_on_violation` set: the run (or the scrub's replay) ends here.
    #[error("'{}' violated at observation {} ({:?}): {}", .0.property, .0.index, .0.time, .0.explanation)]
    Stopped(TraceMonitorStop),
    /// The monitor cannot rewind (`NoKeyframeState`): the scrub changed nothing.
    #[error(transparent)]
    Monitor(#[from] TraceMonitorError),
    /// The scrubber's own error.
    #[error(transparent)]
    Scrub(#[from] ScrubError),
}

/// A [`TraceMonitor`] for a run on the event list (Swift `DEVSTraceMonitor`).
///
/// The run loop owns it and lends it per call, as it lends the clock and the event list: handle each event with
/// [`DevsTraceMonitor::handle`] (the handler returns the state to check), capture keyframes with
/// [`DevsTraceMonitor::capture_keyframe`] (or tell it with [`DevsTraceMonitor::keyframe_captured`]), and scrub with
/// [`DevsTraceMonitor::scrub`], which checks before anything changes that the monitor kept a state for the keyframe
/// the scrubber will restore, rewinds it once the kernel is restored, and replays through the same handler. States
/// kept for later keyframes stay (a scrubber's restore leaves those keyframes in its store); a later capture at the
/// same time replaces them.
#[derive(Debug, Clone)]
pub struct DevsTraceMonitor<S> {
    monitor: TraceMonitor<S>,
    kept: BTreeMap<VirtualTime, MonitorState<S>>,
}

impl<S> DevsTraceMonitor<S> {
    /// Wraps `monitor`; nothing is kept yet.
    #[must_use]
    pub fn new(monitor: TraceMonitor<S>) -> Self {
        Self {
            monitor,
            kept: BTreeMap::new(),
        }
    }

    /// The monitor.
    #[must_use]
    pub fn monitor(&self) -> &TraceMonitor<S> {
        &self.monitor
    }

    /// The monitor, given up.
    #[must_use]
    pub fn into_monitor(self) -> TraceMonitor<S> {
        self.monitor
    }

    /// The keyframe times a state is kept for, in order.
    pub fn kept_keyframes(&self) -> impl Iterator<Item = VirtualTime> + '_ {
        self.kept.keys().copied()
    }

    /// The monitor's reports ([`TraceMonitor::finish`]).
    ///
    /// # Errors
    /// [`TraceError`] from evaluating the undecided bounded indices.
    pub fn finish(&self) -> Result<Vec<MonitorReport>, TraceError> {
        self.monitor.finish()
    }
}

impl<S: Clone> DevsTraceMonitor<S> {
    /// Checks `state`, observed at `observation` ([`TraceMonitor::observe`]): `true` asks the run to stop.
    ///
    /// # Errors
    /// [`TraceError::UnsortedTrace`] if time went backwards.
    pub fn observe(&mut self, observation: &SimObservation, state: S) -> Result<bool, TraceError> {
        self.monitor.observe(observation, state)
    }

    /// Observes `state` after `event` at [`SimObservationPoint::Event`], with the run's `choice_index`.
    ///
    /// # Errors
    /// [`DevsMonitorError::Trace`] if time went backwards, [`DevsMonitorError::Stopped`] when the monitor asks the
    /// run to stop (a violation with `stop_on_violation`).
    pub fn observe_event<T, E>(
        &mut self,
        event: &Scheduled<T>,
        choice_index: Option<usize>,
        state: S,
    ) -> Result<(), DevsMonitorError<E>> {
        let point = SimObservationPoint::Event {
            sequence: event.sequence,
        };
        let observation = SimObservation::new(point, event.time, choice_index);
        if !self.monitor.observe(&observation, state)? {
            return Ok(());
        }
        match self.monitor.first_violation() {
            Some((property, witness)) => Err(DevsMonitorError::Stopped(TraceMonitorStop {
                property: property.to_owned(),
                index: witness.index,
                time: witness.time,
                explanation: witness.explanation.clone(),
            })),
            None => Ok(()),
        }
    }

    /// Runs `handler` on `event` (Swift `observing(_:project:)`) and observes the state it returns, with the
    /// oracle's choice index after the handler.
    ///
    /// # Errors
    /// The handler's error ([`DevsMonitorError::Handler`]), or those of [`DevsTraceMonitor::observe_event`].
    pub fn handle<T, O, E, F>(
        &mut self,
        event: Scheduled<T>,
        ctx: &mut ReplayContext<'_, '_, T, O>,
        handler: F,
    ) -> Result<(), DevsMonitorError<E>>
    where
        O: ChoiceOracle + ?Sized,
        F: FnOnce(&Scheduled<T>, &mut ReplayContext<'_, '_, T, O>) -> Result<S, E>,
    {
        let state = handler(&event, ctx).map_err(DevsMonitorError::Handler)?;
        let choice_index = ctx.generator().choice_index();
        self.observe_event(&event, choice_index, state)
    }

    /// Keeps the monitor's state for the keyframe at `time` (Swift `keyframeCaptured(at:)`), replacing one kept
    /// for that time.
    pub fn keyframe_captured(&mut self, time: VirtualTime) {
        self.kept.insert(time, self.monitor.save());
    }

    /// Whether a state is kept for the keyframe at `time`.
    ///
    /// # Errors
    /// [`TraceMonitorError::NoKeyframeState`] if not.
    pub fn can_rewind(&self, time: VirtualTime) -> Result<(), TraceMonitorError> {
        if self.kept.contains_key(&time) {
            Ok(())
        } else {
            Err(TraceMonitorError::NoKeyframeState { at: time })
        }
    }

    /// Goes back to the state kept for the keyframe at `time` (Swift `rewound(toKeyframeAt:)`); later ones are kept.
    ///
    /// # Errors
    /// [`TraceMonitorError::NoKeyframeState`] if nothing was kept for `time`; the monitor is then unchanged.
    pub fn rewound(&mut self, time: VirtualTime) -> Result<(), TraceMonitorError> {
        let kept = self
            .kept
            .get(&time)
            .cloned()
            .ok_or(TraceMonitorError::NoKeyframeState { at: time })?;
        self.monitor.restore(kept)
    }

    /// Captures a keyframe with `oracle`'s generator and choice index
    /// ([`TimelineScrubber::capture_keyframe_with_oracle`]) and keeps the monitor's state for it.
    ///
    /// # Errors
    /// The capture's [`ScrubError`]; nothing is then kept.
    pub fn capture_keyframe<T, H, O>(
        &mut self,
        scrubber: &mut TimelineScrubber<T, H>,
        targets: &ScrubTargets<'_, T>,
        oracle: &mut O,
        custom_state: BTreeMap<String, String>,
    ) -> Result<SimulationKeyframe<T, H>, ScrubError>
    where
        T: Clone + Serialize,
        H: Clone + Serialize,
        O: ChoiceOracle,
    {
        let keyframe = scrubber.capture_keyframe_with_oracle(targets, oracle, custom_state)?;
        self.keyframe_captured(keyframe.virtual_time);
        Ok(keyframe)
    }

    /// Scrubs to `target` through [`TimelineScrubber::scrub_with_oracle`], replaying every event through `handler`
    /// as [`DevsTraceMonitor::handle`] does, after rewinding the monitor to the keyframe restored.
    ///
    /// # Errors
    /// [`DevsMonitorError::Monitor`] (`NoKeyframeState`) when the monitor kept nothing for that keyframe, before
    /// the clock, event list, oracle or monitor change; the scrubber's errors ([`DevsMonitorError::Scrub`]) as it
    /// documents them; during the replay, those of [`DevsTraceMonitor::handle`] (no roll-back).
    pub fn scrub<T, H, O, E, F>(
        &mut self,
        scrubber: &mut TimelineScrubber<T, H>,
        target: VirtualTime,
        targets: &mut ScrubTargets<'_, T>,
        oracle: &mut O,
        choosing_ties: bool,
        mut handler: F,
    ) -> Result<ScrubResult, DevsMonitorError<E>>
    where
        T: Clone + Serialize,
        H: Clone + Serialize,
        O: ChoiceOracle + Clone,
        F: FnMut(&Scheduled<T>, &mut ReplayContext<'_, '_, T, O>) -> Result<S, E>,
    {
        let mut kept = None;
        if let Some(keyframe) = scrubber.store().nearest_keyframe(target) {
            let time = keyframe.virtual_time;
            self.can_rewind(time)?;
            kept = self.kept.get(&time).cloned();
        }
        let replay = OracleReplay {
            target,
            oracle,
            choosing_ties,
        };
        let rewind = |me: &mut Self, _time: VirtualTime| {
            if let Some(state) = kept {
                me.monitor.state = state;
            }
        };
        let result = scrubber.scrub_with_oracle_rewinding(
            replay,
            targets,
            self,
            rewind,
            |me, event, ctx| me.handle(event, ctx, &mut handler),
        );
        result.map_err(|error| match error {
            ReplayError::Scrub(error) => DevsMonitorError::Scrub(error),
            ReplayError::Handler(error) => error,
        })
    }
}
