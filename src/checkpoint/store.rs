// Copyright (c) 2026 the Sarita project authors

//! The in-memory checkpoint store (Swift `CheckpointStore` without the WAL).

use super::{CheckpointError, KeyframeId, NoHybridState, SimulationKeyframe};
use crate::time::VirtualTime;
use std::collections::{BTreeSet, VecDeque};

/// Keyframes in time order, at most `max_keyframes` of them, earliest evicted first (Swift's `removeFirst`).
///
/// Keyframes with equal times keep the order they were recorded in, whether they arrive in time order or not: an
/// out-of-order keyframe goes after every keyframe at its time (Swift inserts it before them).
/// [`CheckpointStore::nearest_keyframe`] returns the last recorded of several keyframes at the same time (Swift
/// returns whichever its bisection meets first). Lookups are O(log K), recording O(K) at worst.
///
/// With the `journal` feature a store can also write a journal of its changes and be recovered from it
/// (`attach_journal`, `recover_journal`, `reopen_journal`); a clone is never journalled, and equality ignores the
/// journal.
#[derive(Debug)]
#[cfg_attr(not(feature = "journal"), derive(Clone, PartialEq))]
pub struct CheckpointStore<T, H = NoHybridState> {
    pub(super) keyframes: VecDeque<SimulationKeyframe<T, H>>,
    pub(super) ids: BTreeSet<KeyframeId>,
    pub(super) max_keyframes: usize,
    pub(super) next_id: u64,
    #[cfg(feature = "journal")]
    pub(super) journal: Option<super::journal::Journal<T, H>>,
}

impl<T, H> Default for CheckpointStore<T, H> {
    /// An empty store of Swift's default capacity ([`CheckpointStore::DEFAULT_MAX_KEYFRAMES`]).
    fn default() -> Self {
        Self {
            keyframes: VecDeque::new(),
            ids: BTreeSet::new(),
            max_keyframes: Self::DEFAULT_MAX_KEYFRAMES,
            next_id: 1,
            #[cfg(feature = "journal")]
            journal: None,
        }
    }
}

impl<T, H> CheckpointStore<T, H> {
    /// Swift's default capacity.
    pub const DEFAULT_MAX_KEYFRAMES: usize = 1000;

    /// An empty store keeping at most `max_keyframes`; 0 is [`CheckpointError::ZeroCapacity`].
    pub fn new(max_keyframes: usize) -> Result<Self, CheckpointError> {
        if max_keyframes == 0 {
            return Err(CheckpointError::ZeroCapacity);
        }
        Ok(Self {
            keyframes: VecDeque::new(),
            ids: BTreeSet::new(),
            max_keyframes,
            next_id: 1,
            #[cfg(feature = "journal")]
            journal: None,
        })
    }

    /// The most keyframes the store keeps.
    #[must_use]
    pub fn max_keyframes(&self) -> usize {
        self.max_keyframes
    }

    /// A keyframe id this store has not issued and has not seen recorded: 1, 2, 3, …, past any id recorded so far.
    /// Never reused, not after `discard`, `clear` or eviction (it saturates at `u64::MAX`).
    pub fn issue_id(&mut self) -> KeyframeId {
        let id = KeyframeId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    /// Adds a keyframe after every keyframe at or before its time, then evicts the earliest keyframes beyond
    /// `max_keyframes` (an out-of-order keyframe earlier than all others in a full store is itself evicted, as in
    /// Swift). The checksum is not checked here (as in Swift); a restore checks it.
    ///
    /// `DuplicateId` if a keyframe with the same id is in the store (nothing changes). A journalled store writes the
    /// insert first and changes nothing if that fails (`Journal`; also `Journal(InvalidKeyframe)` for a keyframe
    /// whose checksum fails, which recovery would reject).
    pub fn record(&mut self, keyframe: SimulationKeyframe<T, H>) -> Result<(), CheckpointError> {
        if self.ids.contains(&keyframe.id) {
            return Err(CheckpointError::DuplicateId(keyframe.id));
        }
        #[cfg(feature = "journal")]
        self.journal_insert(&keyframe)?;
        self.insert_in_memory(keyframe);
        Ok(())
    }

    /// Inserts a keyframe whose id is not in the store and evicts beyond capacity.
    pub(super) fn insert_in_memory(&mut self, keyframe: SimulationKeyframe<T, H>) {
        self.next_id = self.next_id.max(keyframe.id.get().saturating_add(1));
        self.ids.insert(keyframe.id);
        let time = keyframe.virtual_time;
        let index = self.keyframes.partition_point(|k| k.virtual_time <= time);
        self.keyframes.insert(index, keyframe);
        while self.keyframes.len() > self.max_keyframes {
            if let Some(evicted) = self.keyframes.pop_front() {
                self.ids.remove(&evicted.id);
            }
        }
    }

    /// The latest keyframe at or before `time`: of several at the latest such time, the last recorded. `None` if
    /// every keyframe is later (or the store is empty).
    #[must_use]
    pub fn nearest_keyframe(&self, before_or_at: VirtualTime) -> Option<&SimulationKeyframe<T, H>> {
        let index = self
            .keyframes
            .partition_point(|k| k.virtual_time <= before_or_at);
        index.checked_sub(1).and_then(|i| self.keyframes.get(i))
    }

    /// The keyframe at exactly `time` (the last recorded if several), if any.
    #[must_use]
    pub fn keyframe(&self, at: VirtualTime) -> Option<&SimulationKeyframe<T, H>> {
        self.nearest_keyframe(at).filter(|k| k.virtual_time == at)
    }

    /// The keyframe with this id, if it is in the store.
    #[must_use]
    pub fn get(&self, id: KeyframeId) -> Option<&SimulationKeyframe<T, H>> {
        if !self.ids.contains(&id) {
            return None;
        }
        self.keyframes.iter().find(|k| k.id == id)
    }

    /// Every keyframe, in time order (equal times in recording order).
    pub fn all(&self) -> impl Iterator<Item = &SimulationKeyframe<T, H>> {
        self.keyframes.iter()
    }

    /// Drops the keyframes later than `time` and keeps those at or before it (after a scrub the replay records a
    /// new future). A journalled store journals it first; if that fails the keyframes are still dropped and the
    /// journal is poisoned (see `try_discard`).
    pub fn discard(&mut self, after: VirtualTime) {
        #[cfg(feature = "journal")]
        let _ = self.journal_discard(after);
        self.discard_in_memory(after);
    }

    pub(super) fn discard_in_memory(&mut self, after: VirtualTime) {
        let keep = self.keyframes.partition_point(|k| k.virtual_time <= after);
        for dropped in self.keyframes.drain(keep..) {
            self.ids.remove(&dropped.id);
        }
    }

    /// Removes every keyframe. Issued ids stay issued. Journalled like `discard` (see `try_clear`).
    pub fn clear(&mut self) {
        #[cfg(feature = "journal")]
        let _ = self.journal_clear();
        self.clear_in_memory();
    }

    pub(super) fn clear_in_memory(&mut self) {
        self.keyframes.clear();
        self.ids.clear();
    }

    /// The number of keyframes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keyframes.len()
    }

    /// Whether the store is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keyframes.is_empty()
    }
}
