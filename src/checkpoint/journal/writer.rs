// Copyright (c) 2026 the Sarita project authors

//! Writing the journal: attaching one to a store, and the store's journalled changes.

use super::record::{self, Op};
use super::{JOURNAL_MAGIC, JournalOptions};
use crate::checkpoint::{
    CheckpointError, CheckpointStore, JournalError, KeyframeId, SimulationKeyframe,
};
use crate::time::VirtualTime;
use sarita_core::storage::{
    SyncSegmentedWALReader, SyncSegmentedWALWriter, WALError, WALFormat, WALRetentionPolicy,
};
use serde::Serialize;
use std::fmt;
use std::path::{Path, PathBuf};

type EncodeInsert<T, H> =
    fn(&SimulationKeyframe<T, H>, &[KeyframeId], u64) -> Result<Vec<u8>, CheckpointError>;

/// A store's open journal. The store has no `Serialize` bound, so the journal keeps the encoder and the checksum
/// check of its payload types, taken when it was attached.
pub(in crate::checkpoint) struct Journal<T, H> {
    writer: SyncSegmentedWALWriter,
    encode_insert: EncodeInsert<T, H>,
    is_valid: fn(&SimulationKeyframe<T, H>) -> bool,
    poisoned: Option<String>,
}

impl<T, H> fmt::Debug for Journal<T, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Journal")
            .field("directory", &self.writer.directory())
            .field("sequence", &self.writer.current_sequence_number())
            .field("poisoned", &self.poisoned)
            .finish()
    }
}

pub(super) fn io(error: &WALError) -> JournalError {
    JournalError::Io(error.to_string())
}

impl<T: Serialize, H: Serialize> Journal<T, H> {
    /// A journal writing through `writer`, which is open.
    pub(super) fn new(writer: SyncSegmentedWALWriter) -> Self {
        Self {
            writer,
            encode_insert: record::encode_insert::<T, H>,
            is_valid: record::is_valid::<T, H>,
            poisoned: None,
        }
    }
}

impl<T, H> Journal<T, H> {
    /// An unopened writer for `directory`.
    pub(super) fn writer(directory: PathBuf, options: JournalOptions) -> SyncSegmentedWALWriter {
        SyncSegmentedWALWriter::new(
            directory,
            WALFormat::Binary,
            options.sync_policy,
            JOURNAL_MAGIC,
            options.max_segment_bytes,
            WALRetentionPolicy::Unlimited,
        )
    }

    /// Appends a payload; a failed append poisons the journal. An encoding error writes nothing and does not.
    fn append(&mut self, payload: Result<Vec<u8>, CheckpointError>) -> Result<(), CheckpointError> {
        if let Some(reason) = &self.poisoned {
            return Err(JournalError::Poisoned(reason.clone()).into());
        }
        let payload = payload?;
        self.writer
            .append_with_timestamp(&payload, 0)
            .map(|_| ())
            .map_err(|error| {
                self.poisoned = Some(error.to_string());
                io(&error).into()
            })
    }
}

impl From<JournalError> for CheckpointError {
    fn from(error: JournalError) -> Self {
        Self::Journal(error)
    }
}

impl<T, H> CheckpointStore<T, H> {
    /// The ids `keyframe`'s insertion would evict, earliest first.
    pub(super) fn predict_evicted(&self, keyframe: &SimulationKeyframe<T, H>) -> Vec<KeyframeId> {
        let index = self
            .keyframes
            .partition_point(|k| k.virtual_time <= keyframe.virtual_time);
        let excess = (self.keyframes.len() + 1).saturating_sub(self.max_keyframes);
        (0..excess)
            .filter_map(|i| match i.cmp(&index) {
                std::cmp::Ordering::Less => self.keyframes.get(i).map(|k| k.id),
                std::cmp::Ordering::Equal => Some(keyframe.id),
                std::cmp::Ordering::Greater => self.keyframes.get(i - 1).map(|k| k.id),
            })
            .collect()
    }

    /// The ids `discard(after)` would drop.
    pub(super) fn predict_discarded(&self, after: VirtualTime) -> Vec<KeyframeId> {
        let keep = self.keyframes.partition_point(|k| k.virtual_time <= after);
        self.keyframes.range(keep..).map(|k| k.id).collect()
    }

    /// Journals the insertion of `keyframe` (a new id) before the store changes; nothing without a journal.
    pub(in crate::checkpoint) fn journal_insert(
        &mut self,
        keyframe: &SimulationKeyframe<T, H>,
    ) -> Result<(), CheckpointError> {
        if self.journal.is_none() {
            return Ok(());
        }
        let evicted = self.predict_evicted(keyframe);
        let next_id = self.next_id.max(keyframe.id.get().saturating_add(1));
        let Some(journal) = self.journal.as_mut() else {
            return Ok(());
        };
        if !(journal.is_valid)(keyframe) {
            return Err(JournalError::InvalidKeyframe(keyframe.id).into());
        }
        let payload = (journal.encode_insert)(keyframe, &evicted, next_id);
        journal.append(payload)
    }

    /// Journals `discard(after)` before the store changes; nothing without a journal.
    pub(in crate::checkpoint) fn journal_discard(
        &mut self,
        after: VirtualTime,
    ) -> Result<(), CheckpointError> {
        if self.journal.is_none() {
            return Ok(());
        }
        let op = Op::<&SimulationKeyframe<(), ()>>::Discard {
            after,
            dropped: self.predict_discarded(after),
            next_id: self.next_id,
        };
        let payload = record::encode(op);
        self.journal.as_mut().map_or(Ok(()), |j| j.append(payload))
    }

    /// Journals `clear()` before the store changes; nothing without a journal.
    pub(in crate::checkpoint) fn journal_clear(&mut self) -> Result<(), CheckpointError> {
        if self.journal.is_none() {
            return Ok(());
        }
        let op = Op::<&SimulationKeyframe<(), ()>>::Clear {
            dropped: self.keyframes.iter().map(|k| k.id).collect(),
            next_id: self.next_id,
        };
        let payload = record::encode(op);
        self.journal.as_mut().map_or(Ok(()), |j| j.append(payload))
    }

    /// [`CheckpointStore::discard`], reporting a journal error; on an error the store is unchanged.
    pub fn try_discard(&mut self, after: VirtualTime) -> Result<(), CheckpointError> {
        self.journal_discard(after)?;
        self.discard_in_memory(after);
        Ok(())
    }

    /// [`CheckpointStore::clear`], reporting a journal error; on an error the store is unchanged.
    pub fn try_clear(&mut self) -> Result<(), CheckpointError> {
        self.journal_clear()?;
        self.clear_in_memory();
        Ok(())
    }

    /// Whether the store writes a journal.
    #[must_use]
    pub fn is_journalled(&self) -> bool {
        self.journal.is_some()
    }

    /// The journal's directory, if the store writes one.
    #[must_use]
    pub fn journal_directory(&self) -> Option<&Path> {
        self.journal.as_ref().map(|j| j.writer.directory())
    }

    /// Why the journal accepts nothing more, if an earlier write failed.
    #[must_use]
    pub fn journal_failure(&self) -> Option<&str> {
        self.journal.as_ref().and_then(|j| j.poisoned.as_deref())
    }

    /// Writes the journal's buffer and syncs it unless the policy is `No`. Nothing without a journal.
    pub fn flush_journal(&mut self) -> Result<(), CheckpointError> {
        match self.journal.as_mut() {
            Some(journal) => journal.writer.flush().map_err(|e| io(&e).into()),
            None => Ok(()),
        }
    }

    /// Flushes (per policy) and closes the journal; the store stays as it is, no longer journalled.
    pub fn close_journal(&mut self) -> Result<(), CheckpointError> {
        match self.journal.take() {
            Some(mut journal) => journal.writer.close().map_err(|e| io(&e).into()),
            None => Ok(()),
        }
    }
}

impl<T: Serialize, H: Serialize> CheckpointStore<T, H> {
    /// Starts journalling into `directory` (created if missing), which must hold no WAL segment: writes the `open`
    /// record (the store's capacity, next id and current keyframes) and flushes it per policy. From then on
    /// `record`, `discard` and `clear` are journalled before they change the store.
    ///
    /// `AlreadyAttached`, `NotEmpty` (use [`CheckpointStore::reopen_journal`]), `InvalidKeyframe` for a held
    /// keyframe whose checksum fails, `Io`; on an error the store is not journalled.
    pub fn attach_journal(
        &mut self,
        directory: impl Into<PathBuf>,
        options: JournalOptions,
    ) -> Result<(), CheckpointError> {
        if self.journal.is_some() {
            return Err(JournalError::AlreadyAttached.into());
        }
        if let Some(bad) = self.keyframes.iter().find(|k| !k.is_valid_checksum()) {
            return Err(JournalError::InvalidKeyframe(bad.id).into());
        }
        let directory = directory.into();
        let existing = SyncSegmentedWALReader::new(&directory, WALFormat::Binary)
            .list_segments()
            .map_err(|e| io(&e))?;
        if !existing.is_empty() {
            return Err(JournalError::NotEmpty(directory).into());
        }
        let payload = record::encode(Op::Open {
            max_keyframes: u64::try_from(self.max_keyframes).unwrap_or(u64::MAX),
            next_id: self.next_id,
            keyframes: self.keyframes.iter().collect(),
        })?;
        let mut writer = Journal::<T, H>::writer(directory, options);
        writer.open().map_err(|e| io(&e))?;
        writer
            .append_with_timestamp(&payload, 0)
            .map_err(|e| io(&e))?;
        writer.flush().map_err(|e| io(&e))?;
        self.journal = Some(Journal::new(writer));
        Ok(())
    }
}

impl<T: Clone, H: Clone> Clone for CheckpointStore<T, H> {
    /// A copy of the keyframes, capacity and ids; the copy is not journalled.
    fn clone(&self) -> Self {
        Self {
            keyframes: self.keyframes.clone(),
            ids: self.ids.clone(),
            max_keyframes: self.max_keyframes,
            next_id: self.next_id,
            journal: None,
        }
    }
}

impl<T: PartialEq, H: PartialEq> PartialEq for CheckpointStore<T, H> {
    /// Equal keyframes in the same order, capacity and next id; whether either is journalled does not count.
    fn eq(&self, other: &Self) -> bool {
        self.keyframes == other.keyframes
            && self.ids == other.ids
            && self.max_keyframes == other.max_keyframes
            && self.next_id == other.next_id
    }
}
