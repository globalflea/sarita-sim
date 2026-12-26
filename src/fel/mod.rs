// Copyright (c) 2026 the Sarita project authors

//! The future event list: pending events in `(time, priority, sequence)` order.
//!
//! Entries live in an ordered map keyed by that total order, with an index from [`EventId`] to key, so `cancel`
//! and [`FutureEventList::take`] remove an entry directly. There are no tombstones: `len` counts exactly the
//! pending events, whatever is cancelled.
//!
//! Observable behaviour (results, and `len` after every call) is Swift `FutureEventList`'s for the same calls, with
//! two deliberate differences: ids are a counter instead of random UUIDs, and that counter is never rewound (Swift's
//! sequence counter, which `clear` resets, is kept as [`Scheduled::sequence`] and is still reset).

mod snapshot;
mod ties;

pub use snapshot::FutureEventListSnapshot;
pub(crate) use snapshot::validate as validate_snapshot;
pub use ties::tie_break_site;

use crate::event::{EventId, Scheduled};
use crate::time::VirtualTime;
use std::collections::BTreeMap;

/// The map key: the total order, then the id (unique, so two entries never share a key).
type Key = (VirtualTime, i32, u64, EventId);

fn key_of<T>(entry: &Scheduled<T>) -> Key {
    (entry.time, entry.priority, entry.sequence, entry.id)
}

/// Pending events of a simulation, earliest first; generic over the payload `T`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FutureEventList<T> {
    entries: BTreeMap<Key, Scheduled<T>>,
    index: BTreeMap<EventId, Key>,
    /// The last sequence number given out (Swift's `sequenceCounter`); `clear` resets it.
    sequence_counter: u64,
    /// The next id to give out; starts at 1, never decreases.
    next_id: u64,
}

impl<T> Default for FutureEventList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> FutureEventList<T> {
    /// An empty list; the first event scheduled gets id 1 and sequence 1.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            index: BTreeMap::new(),
            sequence_counter: 0,
            next_id: 1,
        }
    }

    /// Schedules `payload` at `time` with `priority` (lower first among equal times) and returns its id. Among
    /// events with the same time and priority, the earlier scheduled comes first.
    ///
    /// Counters saturate at `u64::MAX`; a list cannot get there (it starts at 1 and
    /// [`FutureEventList::restore`] refuses counters above 2^63).
    pub fn schedule(&mut self, time: VirtualTime, priority: i32, payload: T) -> EventId {
        self.sequence_counter = self.sequence_counter.saturating_add(1);
        let id = EventId::from_raw(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.insert(Scheduled {
            id,
            time,
            priority,
            sequence: self.sequence_counter,
            payload,
        });
        id
    }

    /// The next event, without removing it.
    #[must_use]
    pub fn peek(&self) -> Option<&Scheduled<T>> {
        self.entries.values().next()
    }

    /// Removes and returns the next event.
    pub fn pop(&mut self) -> Option<Scheduled<T>> {
        let (_, entry) = self.entries.pop_first()?;
        self.index.remove(&entry.id);
        Some(entry)
    }

    /// Removes and returns the next event if it is due at or before `now`.
    pub fn pop_due(&mut self, now: VirtualTime) -> Option<Scheduled<T>> {
        if self.next_due()? > now {
            return None;
        }
        self.pop()
    }

    /// The time of the next event.
    #[must_use]
    pub fn next_due(&self) -> Option<VirtualTime> {
        self.peek().map(|entry| entry.time)
    }

    /// Removes the pending event `id`. Returns `true` only if it was pending; cancelling an event that already
    /// fired, was already cancelled or was never scheduled changes nothing and returns `false`.
    pub fn cancel(&mut self, id: EventId) -> bool {
        self.take(id).is_some()
    }

    /// Removes and returns the pending event `id`, wherever it is in the order (for a caller's own tie policy).
    pub fn take(&mut self, id: EventId) -> Option<Scheduled<T>> {
        let key = self.index.remove(&id)?;
        self.entries.remove(&key)
    }

    /// The pending event `id`.
    #[must_use]
    pub fn get(&self, id: EventId) -> Option<&Scheduled<T>> {
        self.index.get(&id).and_then(|key| self.entries.get(key))
    }

    /// Whether `id` is pending.
    #[must_use]
    pub fn contains(&self, id: EventId) -> bool {
        self.index.contains_key(&id)
    }

    /// The number of pending events.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no event is pending.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes every pending event and resets the sequence counter (as Swift does). Ids are not reused.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.sequence_counter = 0;
    }

    /// The times of the pending events, earliest first.
    #[must_use]
    pub fn pending_times(&self) -> Vec<VirtualTime> {
        self.entries.values().map(|entry| entry.time).collect()
    }

    /// The pending events in order.
    pub fn iter(&self) -> impl Iterator<Item = &Scheduled<T>> {
        self.entries.values()
    }

    /// The events due at the head's time (every priority), in order: the candidates of a caller's tie policy.
    /// Empty when the list is.
    pub fn at_head_time(&self) -> impl Iterator<Item = &Scheduled<T>> {
        let head = self.next_due();
        self.entries
            .values()
            .take_while(move |entry| Some(entry.time) == head)
    }

    /// The events tied with the head on `(time, priority)`, in sequence order (the head first). Empty when the
    /// list is.
    pub fn tied_with_head(&self) -> impl Iterator<Item = &Scheduled<T>> {
        let head = self.peek().map(|entry| (entry.time, entry.priority));
        self.entries
            .values()
            .take_while(move |entry| Some((entry.time, entry.priority)) == head)
    }

    /// The last sequence number given out.
    #[must_use]
    pub fn sequence_counter(&self) -> u64 {
        self.sequence_counter
    }

    /// The id the next scheduled event will get.
    #[must_use]
    pub fn next_id(&self) -> EventId {
        EventId::from_raw(self.next_id)
    }

    fn insert(&mut self, entry: Scheduled<T>) {
        let key = key_of(&entry);
        self.index.insert(entry.id, key);
        self.entries.insert(key, entry);
    }
}
