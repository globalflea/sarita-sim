// Copyright (c) 2026 the Sarita project authors

//! Observations of a run, as an online monitor sees them.

use crate::time::VirtualTime;

/// Where in a run an observation was made (Swift's `SimObservationPoint`).
///
/// Swift's `.event` case carries the whole `SimulationEvent`; the Rust event type does not exist yet (step P2), so
/// [`SimObservationPoint::Event`] carries the event's sequence number, the one field that identifies it stably.
/// The enum is `#[non_exhaustive]` so the event case can grow when the kernel has events.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SimObservationPoint {
    /// After a future-event-list event was dispatched and the model's outputs were propagated.
    Event {
        /// The event's monotonic sequence number.
        sequence: u64,
    },
    /// After the discrete systems due at a boundary ran.
    Discrete,
    /// At sample `k` of the run's grid.
    Sample(u64),
}

/// One observation of a run.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimObservation {
    /// Where it was made.
    pub point: SimObservationPoint,
    /// When it was made.
    pub time: VirtualTime,
    /// The run's choice index when the observation was made: the choices a replay needs to reach this point.
    /// `None` without a counting oracle.
    pub choice_index: Option<usize>,
}

impl SimObservation {
    /// An observation at `point` and `time`.
    #[must_use]
    pub fn new(point: SimObservationPoint, time: VirtualTime, choice_index: Option<usize>) -> Self {
        Self {
            point,
            time,
            choice_index,
        }
    }
}
