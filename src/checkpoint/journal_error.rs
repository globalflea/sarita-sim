// Copyright (c) 2026 the Sarita project authors

//! Errors and reports of the checkpoint journal (the `journal` feature). The types exist without the feature too, so
//! [`super::CheckpointError`] has the same shape whatever features are on; without it nothing produces them.

use super::KeyframeId;
use std::path::PathBuf;
use thiserror::Error;

/// Why a complete, intact WAL frame of the journal is not a record recovery can apply.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RecordFault {
    /// The record's format version is not one this build reads.
    #[error("unsupported journal record version {0}")]
    UnsupportedVersion(u32),

    /// The payload is not a journal record (or not one for this payload type).
    #[error("malformed journal record: {0}")]
    Malformed(String),

    /// An inserted keyframe's Adler-32 does not match its fields.
    #[error("{id}: checksum {expected:#010x} does not match its fields")]
    KeyframeChecksum {
        /// The keyframe's id.
        id: KeyframeId,
        /// The checksum the record carries.
        expected: u32,
    },

    /// The record does not follow from the records before it (a second `open`, a first record that is not `open`,
    /// an eviction or discard that drops other keyframes than replay does, a duplicate id, a next id going back).
    #[error("journal record inconsistent with the replayed store: {0}")]
    Inconsistent(String),

    /// The frame's sequence number is not its predecessor's plus one (the header's sequence field is not covered
    /// by the frame CRC, so this check catches damage there).
    #[error("sequence number {found}, expected {expected}")]
    SequenceGap {
        /// The sequence number the frame should have.
        expected: u64,
        /// The one it has.
        found: u64,
    },

    /// The frame's timestamp is not 0 (the journal writes 0; the field is not covered by the frame CRC).
    #[error("frame timestamp {0}, expected 0")]
    Timestamp(i64),
}

/// Errors of the checkpoint journal: writing (wrapped in [`super::CheckpointError::Journal`]) and recovery.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum JournalError {
    /// A file-system or WAL-writer error (open, append, flush, sync, directory listing).
    #[error("journal I/O error: {0}")]
    Io(String),

    /// A damaged WAL frame that is not a torn tail: a CRC or magic mismatch, a cut frame in a segment other than
    /// the newest, or a cut frame followed by an intact one.
    #[error("damaged journal frame in {segment} at byte {offset}: {reason}")]
    Damaged {
        /// The segment file.
        segment: PathBuf,
        /// Byte offset of the frame in that segment.
        offset: u64,
        /// What is wrong.
        reason: String,
    },

    /// An intact frame whose record cannot be applied.
    #[error("journal record in {segment} at byte {offset}: {fault}")]
    Record {
        /// The segment file.
        segment: PathBuf,
        /// Byte offset of the frame in that segment.
        offset: u64,
        /// What is wrong.
        fault: RecordFault,
    },

    /// The directory holds no complete journal record (no `open` record): nothing was journalled, or the crash
    /// came while the journal was being attached.
    #[error("no journal in {0} (no complete open record)")]
    NoJournal(PathBuf),

    /// `attach_journal` on a directory that already holds WAL segments (use `reopen_journal` to continue one).
    #[error("{0} already holds a journal")]
    NotEmpty(PathBuf),

    /// The store already writes a journal.
    #[error("the store already writes a journal")]
    AlreadyAttached,

    /// A journalled store refuses a keyframe whose checksum does not match its fields: recovery would reject it.
    #[error("{0}: invalid checksum, not journalled")]
    InvalidKeyframe(KeyframeId),

    /// An earlier journal write failed; the journal accepts nothing more (recover from the directory).
    #[error("journal unusable after an earlier failure: {0}")]
    Poisoned(String),
}

/// A torn tail recovery tolerated: the newest segment ends in a frame cut short (a crash during an append).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalTear {
    /// The newest segment.
    pub segment: PathBuf,
    /// Byte offset where the cut frame starts.
    pub offset: u64,
    /// Bytes from `offset` to the end of the segment, which were dropped.
    pub dropped_bytes: u64,
    /// 0-based index of the torn record in the journal (the number of complete records before it).
    pub record_index: usize,
    /// The sequence number the torn record would have had.
    pub sequence_number: u64,
}

/// What recovery read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JournalRecovery {
    /// Complete records applied (the `open` record included).
    pub records: usize,
    /// Segment files read.
    pub segments: usize,
    /// The torn tail, if one was dropped.
    pub torn_tail: Option<JournalTear>,
}
