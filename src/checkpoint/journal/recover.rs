// Copyright (c) 2026 the Sarita project authors

//! Recovery: rebuilding a store from its journal (Swift `CheckpointStore.recoverFromWAL`).

use super::read::{Frame, read_frames};
use super::record::{self, Op};
use super::writer::io;
use super::{Journal, JournalOptions};
use crate::checkpoint::{
    CheckpointStore, JournalError, JournalRecovery, KeyframeId, RecordFault, SimulationKeyframe,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

fn inconsistent(what: String) -> RecordFault {
    RecordFault::Inconsistent(what)
}

impl<T, H> CheckpointStore<T, H>
where
    T: Serialize + DeserializeOwned,
    H: Serialize + DeserializeOwned,
{
    /// Rebuilds the journalled store from `directory`: the store after the last complete record, with the capacity
    /// it was journalled with; not journalled itself. A torn tail of the newest segment is dropped and reported;
    /// any other damage is an error naming segment and offset (see the `journal` module documentation), and no
    /// record is ever skipped.
    pub fn recover_journal(
        directory: impl AsRef<Path>,
    ) -> Result<(Self, JournalRecovery), JournalError> {
        let directory = directory.as_ref();
        let read = read_frames(directory)?;
        let mut frames = read.frames.into_iter();
        let first = frames
            .next()
            .ok_or_else(|| JournalError::NoJournal(directory.to_path_buf()))?;
        let mut store = Self::open_from(&first)?;
        let mut records = 1;
        for frame in frames {
            store.apply(&frame).map_err(|fault| JournalError::Record {
                segment: frame.segment.clone(),
                offset: frame.record.offset,
                fault,
            })?;
            records += 1;
        }
        let recovery = JournalRecovery {
            records,
            segments: read.segments,
            torn_tail: read.torn_tail,
        };
        Ok((store, recovery))
    }

    /// [`CheckpointStore::recover_journal`], then continues the journal: cuts the torn tail, if any, off the newest
    /// segment and journals the store's later changes into the same directory with `options` (the caller's sync
    /// policy; Swift's `continueWriting` always used its default).
    pub fn reopen_journal(
        directory: impl Into<PathBuf>,
        options: JournalOptions,
    ) -> Result<(Self, JournalRecovery), JournalError> {
        let directory = directory.into();
        let (mut store, recovery) = Self::recover_journal(&directory)?;
        let mut writer = Journal::<T, H>::writer(directory, options);
        writer.open().map_err(|e| io(&e))?;
        store.journal = Some(Journal::new(writer));
        Ok((store, recovery))
    }

    /// The empty store an `open` record describes, with its keyframes recorded.
    fn open_from(frame: &Frame) -> Result<Self, JournalError> {
        let locate = |fault| JournalError::Record {
            segment: frame.segment.clone(),
            offset: frame.record.offset,
            fault,
        };
        let Op::Open {
            max_keyframes,
            next_id,
            keyframes,
        } = record::decode::<T, H>(&frame.record.payload).map_err(locate)?
        else {
            return Err(locate(inconsistent(
                "the first record is not `open`".into(),
            )));
        };
        let capacity = usize::try_from(max_keyframes).unwrap_or(usize::MAX);
        let mut store = Self::new(capacity).map_err(|e| locate(inconsistent(e.to_string())))?;
        for keyframe in keyframes {
            store.replay_insert(keyframe, &[]).map_err(locate)?;
        }
        store.set_next_id(next_id).map_err(locate)?;
        Ok(store)
    }

    /// Applies one record after `open`, checking it against the store.
    fn apply(&mut self, frame: &Frame) -> Result<(), RecordFault> {
        match record::decode::<T, H>(&frame.record.payload)? {
            Op::Open { .. } => Err(inconsistent("a second `open` record".into())),
            Op::Insert {
                keyframe,
                evicted,
                next_id,
            } => {
                self.replay_insert(keyframe, &evicted)?;
                self.set_next_id(next_id)
            }
            Op::Discard {
                after,
                dropped,
                next_id,
            } => {
                expect_ids("discard", &self.predict_discarded(after), &dropped)?;
                self.discard_in_memory(after);
                self.set_next_id(next_id)
            }
            Op::Clear { dropped, next_id } => {
                let held: Vec<KeyframeId> = self.keyframes.iter().map(|k| k.id).collect();
                expect_ids("clear", &held, &dropped)?;
                self.clear_in_memory();
                self.set_next_id(next_id)
            }
        }
    }

    /// Inserts a journalled keyframe after checking its checksum, its id and the eviction it causes.
    fn replay_insert(
        &mut self,
        keyframe: SimulationKeyframe<T, H>,
        evicted: &[KeyframeId],
    ) -> Result<(), RecordFault> {
        if !keyframe.is_valid_checksum() {
            return Err(RecordFault::KeyframeChecksum {
                id: keyframe.id,
                expected: keyframe.checksum,
            });
        }
        if self.ids.contains(&keyframe.id) {
            return Err(inconsistent(format!("{} inserted twice", keyframe.id)));
        }
        expect_ids("eviction", &self.predict_evicted(&keyframe), evicted)?;
        self.insert_in_memory(keyframe);
        Ok(())
    }

    /// Sets the next id from a record; it never goes back.
    fn set_next_id(&mut self, next_id: u64) -> Result<(), RecordFault> {
        if next_id < self.next_id {
            return Err(inconsistent(format!(
                "next id {next_id} below {}",
                self.next_id
            )));
        }
        self.next_id = next_id;
        Ok(())
    }
}

fn expect_ids(
    what: &str,
    replayed: &[KeyframeId],
    recorded: &[KeyframeId],
) -> Result<(), RecordFault> {
    if replayed == recorded {
        return Ok(());
    }
    Err(inconsistent(format!(
        "{what} drops {replayed:?} on replay, the record says {recorded:?}"
    )))
}
