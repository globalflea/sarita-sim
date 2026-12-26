// Copyright (c) 2026 the Sarita project authors

//! The checkpoint journal (feature `journal`): a write-ahead log of a [`CheckpointStore`]'s changes, and recovery of
//! the store from it (Swift `CheckpointStore(walDirectory:)` and `recoverFromWAL`). Synchronous: it writes through
//! `sarita-core`'s [`SyncSegmentedWALWriter`] and reads with its synchronous readers; no Tokio.
//!
//! # Records
//!
//! Each change is one binary WAL frame (`sarita-core` framing: 32-byte header, CRC-64 of the payload) with the
//! journal's own magic [`JOURNAL_MAGIC`], timestamp 0 and consecutive sequence numbers from 1. The payload is
//! compact JSON, its first member the format version, `{"v":1,"op":{...}}`, the operation one of:
//!
//! - `{"open":{"max_keyframes":M,"next_id":N,"keyframes":[K…]}}`: the first record; the store's capacity, next id
//!   and the keyframes it already held when the journal was attached, in store order.
//! - `{"insert":{"keyframe":K,"evicted":[id…],"next_id":N}}`: a recorded keyframe, the ids its insertion evicted
//!   (earliest first) and the store's next id afterwards.
//! - `{"discard":{"after":t,"dropped":[id…],"next_id":N}}`: `discard(after)` and the ids it dropped.
//! - `{"clear":{"dropped":[id…],"next_id":N}}`: `clear()` and the ids it dropped.
//!
//! `K` is a [`SimulationKeyframe`] as serde writes it: the fields of its canonical encoding in canonical order, then
//! `checksum`; doubles are bit patterns. Recovery replays the records into an empty store of capacity
//! `M`, checking every keyframe's checksum and that each eviction and discard drops exactly the recorded ids, so the
//! result is the journalled store (same keyframes, same order among equal times, same ids, same next id), not a
//! larger one. `issue_id` alone writes nothing: the next id it advances is carried by the next record.
//!
//! # Failures
//!
//! Recovery tolerates one thing: a torn tail, a final frame of the newest segment cut short (reported in
//! [`JournalRecovery::torn_tail`]). Anything else is a [`JournalError`] naming segment and byte offset, never a
//! skipped record: a CRC or magic mismatch, a cut frame in an older segment or followed by an intact frame, a
//! sequence gap, a non-zero timestamp, an unknown version, an undecodable payload, a keyframe whose checksum fails,
//! a record that does not follow from those before it.
//!
//! Writing is write-ahead: `record` encodes and appends before it changes the store, so a failed append leaves the
//! store as it was. After any write error the journal is poisoned: further journalled changes fail with
//! [`JournalError::Poisoned`] (`discard` and `clear`, which cannot fail, still change the store and leave the
//! journal poisoned; use `try_discard` / `try_clear` to see the error). The directory then holds a prefix of the
//! changes; recover from it.
//!
//! # What survives a crash, per sync policy
//!
//! Recovery always yields the store as it was after some prefix of the journalled changes (segments never pruned:
//! retention is unlimited). Which prefix:
//!
//! - [`WALSyncPolicy::Always`]: every change whose call returned `Ok`, after a process or an OS crash; the change in
//!   flight may be there or be a torn tail.
//! - [`WALSyncPolicy::EverySecond`] (Swift's default): changes are buffered (64 KiB) and written and synced when the
//!   buffer fills, on `flush_journal` / `close_journal`, at segment rollover, and by the first change at least one
//!   second after the last sync (no background thread: an idle store does not sync). Process crash: the unwritten
//!   buffer is lost (at most 64 KiB, at most about one second of changes, unless the store sat idle). OS crash: at
//!   least every change up to the last sync.
//! - [`WALSyncPolicy::No`]: buffered as above, never synced (rollover still syncs the outgoing segment). Process
//!   crash: the unwritten buffer is lost. OS crash: whatever the OS wrote back; normally a prefix, no guarantee.
//!
//! [`CheckpointStore`]: super::CheckpointStore
//! [`SimulationKeyframe`]: super::SimulationKeyframe
//! [`SyncSegmentedWALWriter`]: sarita_core::storage::SyncSegmentedWALWriter
//! [`JournalError`]: super::JournalError
//! [`JournalError::Poisoned`]: super::JournalError::Poisoned
//! [`JournalRecovery::torn_tail`]: super::JournalRecovery::torn_tail

mod read;
mod record;
mod recover;
mod writer;

pub(super) use writer::Journal;

use sarita_core::storage::WALSyncPolicy;

/// The frame magic of journal segments. Its first byte, 0xC7, followed by 0x4A is not valid UTF-8, so it never
/// occurs inside a record's JSON payload.
pub const JOURNAL_MAGIC: u32 = 0xC74A_4E01;

/// The record format version this build writes and reads.
pub const JOURNAL_VERSION: u32 = 1;

/// How a journal is written. The segments are never pruned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalOptions {
    /// When appends reach the disk (see the module documentation for what survives a crash).
    pub sync_policy: WALSyncPolicy,
    /// Segment size limit in bytes (at least 32); a record larger than a segment goes alone into a fresh one.
    pub max_segment_bytes: u64,
}

impl JournalOptions {
    /// Default segment size: 16 MiB.
    pub const DEFAULT_MAX_SEGMENT_BYTES: u64 = 16 * 1024 * 1024;

    /// Options with this sync policy and the default segment size.
    #[must_use]
    pub const fn with_sync_policy(sync_policy: WALSyncPolicy) -> Self {
        Self {
            sync_policy,
            max_segment_bytes: Self::DEFAULT_MAX_SEGMENT_BYTES,
        }
    }
}

impl Default for JournalOptions {
    /// `EverySecond` (Swift's default) and 16 MiB segments.
    fn default() -> Self {
        Self::with_sync_policy(WALSyncPolicy::EverySecond)
    }
}
