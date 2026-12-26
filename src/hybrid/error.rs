// Copyright (c) 2026 the Sarita project authors

//! Errors of a hybrid run or scrub (Swift `HybridSimulationError`), with the handler's and observer's own error
//! type `E` carried as it is.

use crate::checkpoint::{KeyframeId, ScrubError};
use crate::choice::ChoiceError;
use crate::error::SimError;
use crate::event::{Scheduled, SimEvent};
use crate::time::VirtualTime;
use sarita_sim_dynamics::DynError;
use thiserror::Error;

/// Why a hybrid run or scrub failed. `E` is the error type of the caller's handlers and observer.
///
/// A failed run is not resumed: its session is dropped (the next `run` starts a fresh one from the clock's time),
/// and the model, clock and event list are left where the failure found them (Swift's behaviour).
#[derive(Debug, Error, Clone, PartialEq)]
pub enum HybridError<E> {
    /// The sample or keyframe interval is shorter than 1 µs.
    #[error("invalid interval {0:?}: at least 1 µs")]
    InvalidInterval(VirtualTime),
    /// A time the bridge would have to use is not a whole µs (the grid, the trace specs and Swift
    /// are in µs).
    #[error("{0:?} is not a whole microsecond")]
    NotWholeMicros(VirtualTime),
    /// `until` (or the clock's cap) lies before the clock's time.
    #[error("the run ends at {end:?}, before its start {start:?}")]
    EndBeforeStart {
        /// The clock's time.
        start: VirtualTime,
        /// The capped end.
        end: VirtualTime,
    },
    /// An event is due before the bridge's time, so dispatching it would move the clock backwards.
    #[error("event {event} is due before {now:?}")]
    EventInPast {
        /// The event (still pending).
        event: Box<Scheduled<SimEvent>>,
        /// The bridge's time.
        now: VirtualTime,
    },
    /// Something other than the bridge moved the clock (between two slices of a run, or before a run continued its
    /// session): it no longer reads the bridge's time `expected`; or the clock did not reach the time the bridge
    /// advanced it to.
    #[error("the clock reads {actual:?}, the bridge expected {expected:?}")]
    ClockDesync {
        /// The time the bridge expected.
        expected: VirtualTime,
        /// The clock's time.
        actual: VirtualTime,
    },
    /// More than `same_instant_limit` handler steps at one instant (a zero-delay livelock).
    #[error("more than the same-instant limit of handler steps at {at:?}")]
    ZenoLimit {
        /// The instant.
        at: VirtualTime,
    },
    /// A run is suspended (or paused) and this call is not its continuation: a run with another request, a scrub
    /// or a keyframe capture. Continue it with the same request or [`crate::hybrid::HybridSimulation::cancel`] it.
    #[error("a run is suspended; continue or cancel it first")]
    AlreadyRunning,
    /// A keyframe was requested before any run set up a sample grid.
    #[error("no run has set up a sample grid yet")]
    NoRun,
    /// The keyframe found for a scrub holds no model state.
    #[error("{id} holds no model state")]
    KeyframeWithoutModelState {
        /// The keyframe.
        id: KeyframeId,
    },
    /// A time overflowed (an event scheduled too far ahead).
    #[error(transparent)]
    Time(#[from] SimError),
    /// The continuous model failed.
    #[error("dynamics: {0}")]
    Dynamics(DynError),
    /// The choice oracle failed (a scrub's reposition).
    #[error(transparent)]
    Choice(#[from] ChoiceError),
    /// Capturing or restoring a keyframe failed.
    #[error(transparent)]
    Scrub(#[from] ScrubError),
    /// A handler failed; the run stopped right after it returned.
    #[error("handler failed: {0}")]
    Handler(E),
    /// The observer failed.
    #[error("observer failed: {0}")]
    Observer(E),
}

impl<E> From<DynError> for HybridError<E> {
    fn from(error: DynError) -> Self {
        Self::Dynamics(error)
    }
}

impl<E> HybridError<E> {
    /// The trace spec's name for the errors it models (`"eventInPast"`, `"zenoLimit"`), `None` for the others.
    #[must_use]
    pub fn trace_name(&self) -> Option<&'static str> {
        match self {
            Self::EventInPast { .. } => Some("eventInPast"),
            Self::ZenoLimit { .. } => Some("zenoLimit"),
            _ => None,
        }
    }
}
