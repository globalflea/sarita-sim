// Copyright (c) 2026 the Sarita project authors

//! What a hybrid run did (Swift `HybridRunSummary`) and the counters it keeps while running (Swift `RunCounters`).

use super::error::HybridError;
use crate::time::VirtualTime;

/// What a hybrid run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HybridRunSummary {
    /// The virtual time the run reached.
    pub reached: VirtualTime,
    /// Events of the event list dispatched to the handlers, state events included.
    pub dispatched_events: usize,
    /// State events (watcher zero crossings) the run scheduled.
    pub state_events: usize,
    /// Keyframes the run captured.
    pub keyframes: usize,
    /// Whether a handler ended the run early with `HybridContext::stop`.
    pub stopped_by_handler: bool,
    /// Whether the observer ended the run early.
    pub stopped_by_observer: bool,
}

/// Counters of one `advance` (one run call and its continuations, or one scrub's replay).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunCounters {
    pub(crate) replaying: bool,
    pub(crate) dispatched_events: usize,
    pub(crate) state_events: usize,
    pub(crate) keyframes: usize,
    pub(crate) stopped: bool,
    pub(crate) stopped_by_observer: bool,
    instant_micros: i64,
    steps_at_instant: usize,
}

impl RunCounters {
    pub(crate) fn new(replaying: bool) -> Self {
        Self {
            replaying,
            dispatched_events: 0,
            state_events: 0,
            keyframes: 0,
            stopped: false,
            stopped_by_observer: false,
            instant_micros: i64::MIN,
            steps_at_instant: 0,
        }
    }

    /// Whether one more handler step at `micros` stays within `limit` (Swift `countStep`'s guard), without
    /// counting it.
    pub(crate) fn check_step<E>(&self, micros: i64, limit: usize) -> Result<(), HybridError<E>> {
        let used = if micros == self.instant_micros {
            self.steps_at_instant
        } else {
            0
        };
        if used < limit {
            return Ok(());
        }
        Err(HybridError::ZenoLimit {
            at: super::advance::time_of(micros)?,
        })
    }

    /// Counts one handler step at `micros` (call after [`RunCounters::check_step`]).
    pub(crate) fn count_step(&mut self, micros: i64) {
        if micros != self.instant_micros {
            self.instant_micros = micros;
            self.steps_at_instant = 0;
        }
        self.steps_at_instant += 1;
    }

    /// The summary at `reached`.
    pub(crate) fn summary(&self, reached: VirtualTime) -> HybridRunSummary {
        HybridRunSummary {
            reached,
            dispatched_events: self.dispatched_events,
            state_events: self.state_events,
            keyframes: self.keyframes,
            stopped_by_handler: self.stopped && !self.stopped_by_observer,
            stopped_by_observer: self.stopped_by_observer,
        }
    }
}
