// Copyright (c) 2026 the Sarita project authors

//! What a future event list holds: event ids, scheduled entries and the DEVS event payload.

use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

/// The identity of a scheduled event: 1, 2, 3, … in scheduling order, from a counter of its list that is never
/// rewound or reused (not by [`crate::FutureEventList::clear`], not by [`crate::FutureEventList::restore`]).
///
/// It is not the tie-order sequence number ([`Scheduled::sequence`]), which follows Swift's counter.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct EventId(u64);

impl EventId {
    /// An id with this raw value (for decoding, and for ids a list never issued).
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The raw value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// An entry of a future event list. Entries are ordered by the total key `(time, priority, sequence)`, lower
/// first: earliest time, then lowest priority value, then first scheduled (Swift `SimulationEvent.<`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheduled<T> {
    /// The event's identity in its list.
    pub id: EventId,
    /// When the event is due.
    pub time: VirtualTime,
    /// Order among events due at the same time; lower first.
    pub priority: i32,
    /// Insertion order among events with the same time and priority (Swift's `sequenceID`).
    pub sequence: u64,
    /// What happens.
    pub payload: T,
}

impl<T> Scheduled<T> {
    /// The ordering key `(time, priority, sequence)`.
    #[must_use]
    pub fn key(&self) -> (VirtualTime, i32, u64) {
        (self.time, self.priority, self.sequence)
    }

    /// Orders two entries by their keys (Swift `SimulationEvent.<`); the payload takes no part.
    #[must_use]
    pub fn cmp_key(&self, other: &Self) -> Ordering {
        self.key().cmp(&other.key())
    }
}

/// The payload of a DEVS simulation event (Swift `SimulationEvent`'s `tag` and `eventDescription`).
/// `FutureEventList<SimEvent>` is the list that matches Swift's `FutureEventList`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct SimEvent {
    /// Classification of the event (`"NETWORK_PACKET"`, `"ORDER_FILL"`, …).
    pub tag: String,
    /// Optional free text.
    pub description: String,
}

impl SimEvent {
    /// An event with a tag and a description.
    pub fn new(tag: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            description: description.into(),
        }
    }

    /// An event with a tag and no description.
    pub fn tagged(tag: impl Into<String>) -> Self {
        Self::new(tag, "")
    }
}

/// `tag: '<tag>'`, the payload's part of Swift's description.
impl fmt::Display for SimEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tag: '{}'", self.tag)
    }
}

/// Swift's `SimulationEvent.description`:
/// `SimulationEvent(time: HH:MM:SS.mmm, prio: <priority>, seq: <sequence>, tag: '<tag>')`.
impl fmt::Display for Scheduled<SimEvent> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "SimulationEvent(time: {}, prio: {}, seq: {}, {})",
            self.time.clock_string(),
            self.priority,
            self.sequence,
            self.payload
        )
    }
}
