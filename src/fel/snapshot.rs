// Copyright (c) 2026 the Sarita project authors

//! Snapshot and restore of a future event list, for checkpoints.

use super::FutureEventList;
use crate::error::SimError;
use crate::event::Scheduled;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The largest counter value [`FutureEventList::restore`] accepts (2^63): from there a list cannot schedule enough
/// events to exhaust a `u64`.
const MAX_RESTORED_COUNTER: u64 = 1 << 63;

/// The pending events of a list, in order, and its counters. Serialisable when the payload is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FutureEventListSnapshot<T> {
    /// The pending events, earliest first.
    pub pending: Vec<Scheduled<T>>,
    /// The last sequence number given out (Swift's `sequenceCounter`).
    pub sequence_counter: u64,
    /// The id the list would have given out next.
    pub next_id: u64,
}

impl<T: Clone> FutureEventList<T> {
    /// The pending events and the counters.
    #[must_use]
    pub fn snapshot(&self) -> FutureEventListSnapshot<T> {
        FutureEventListSnapshot {
            pending: self.entries.values().cloned().collect(),
            sequence_counter: self.sequence_counter,
            next_id: self.next_id,
        }
    }

    /// Replaces the pending events with the snapshot's and sets the sequence counter to the snapshot's (as Swift
    /// does). The id counter becomes the larger of its own value and the snapshot's, so no id is ever given out
    /// twice by this list.
    ///
    /// A snapshot that repeats an id, holds an id at or past its own `next_id`, or has a counter above 2^63 is
    /// `SimError::InvalidCheckpoint` and leaves the list unchanged (Swift stops the process on a repeated id).
    pub fn restore(&mut self, snapshot: &FutureEventListSnapshot<T>) -> Result<(), SimError> {
        validate(snapshot)?;
        self.entries.clear();
        self.index.clear();
        for entry in &snapshot.pending {
            self.insert(entry.clone());
        }
        self.sequence_counter = snapshot.sequence_counter;
        self.next_id = self.next_id.max(snapshot.next_id);
        Ok(())
    }
}

/// The checks [`FutureEventList::restore`] makes before changing anything (also used by the timeline scrubber to
/// check a whole keyframe before restoring any part of it).
pub(crate) fn validate<T>(snapshot: &FutureEventListSnapshot<T>) -> Result<(), SimError> {
    if snapshot.sequence_counter > MAX_RESTORED_COUNTER || snapshot.next_id > MAX_RESTORED_COUNTER {
        return Err(SimError::InvalidCheckpoint(format!(
            "event list counters out of range (sequence {}, next id {})",
            snapshot.sequence_counter, snapshot.next_id
        )));
    }
    let mut seen = BTreeSet::new();
    for entry in &snapshot.pending {
        if entry.id.get() >= snapshot.next_id {
            return Err(SimError::InvalidCheckpoint(format!(
                "event {} is not below the snapshot's next id {}",
                entry.id, snapshot.next_id
            )));
        }
        if !seen.insert(entry.id) {
            return Err(SimError::InvalidCheckpoint(format!(
                "the snapshot repeats event {}",
                entry.id
            )));
        }
    }
    Ok(())
}
