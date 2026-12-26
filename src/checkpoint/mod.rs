// Copyright (c) 2026 the Sarita project authors

//! Checkpoints: verifiable keyframes of a simulation's whole state ([`SimulationKeyframe`], Swift
//! `SimulationKeyframe`) and the in-memory store that finds the keyframe to restart from ([`CheckpointStore`],
//! Swift `CheckpointStore` without the WAL, which is a later step), and the timeline scrubber that captures keyframes
//! of a run and scrubs back and forth through it ([`TimelineScrubber`]). With the `journal` feature, the store's
//! write-ahead journal and recovery (module `journal`).

#[cfg(feature = "journal")]
pub mod journal;
mod journal_error;
mod keyframe;
mod scrub;
mod scrub_types;
mod scrubber;
mod store;

#[cfg(feature = "journal")]
pub use journal::{JOURNAL_MAGIC, JOURNAL_VERSION, JournalOptions};
pub use journal_error::{JournalError, JournalRecovery, JournalTear, RecordFault};
pub use keyframe::{KeyframeParts, SimulationKeyframe};
pub(crate) use scrub::OracleReplay;
pub use scrub_types::{
    CaptureExtras, ReplayContext, ReplayError, ScrubError, ScrubResult, ScrubTargets,
    TimelineScrubberObserver,
};
pub use scrubber::TimelineScrubber;
pub use store::CheckpointStore;

use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// The identity of a keyframe: an integer that is never reused (Swift uses random UUIDs). Issued by
/// [`CheckpointStore::issue_id`] or chosen by the caller.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct KeyframeId(pub u64);

impl KeyframeId {
    /// The raw value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for KeyframeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "keyframe {}", self.0)
    }
}

/// The hybrid state of a keyframe that has none: the default `H` of [`SimulationKeyframe`] until the hybrid bridge
/// defines its own state type.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct NoHybridState;

/// Errors of keyframes and the checkpoint store.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CheckpointError {
    /// The keyframe's canonical encoding failed (a payload whose `Serialize` fails); no checksum is computed over
    /// partial data.
    #[error("keyframe encoding failed: {0}")]
    Encoding(String),

    /// A store must keep at least one keyframe (Swift traps).
    #[error("a checkpoint store must keep at least one keyframe")]
    ZeroCapacity,

    /// A keyframe with this id is already in the store.
    #[error("{0} is already in the store")]
    DuplicateId(KeyframeId),

    /// The store's journal failed or refused the change (feature `journal`; never produced without it).
    #[error("checkpoint journal: {0}")]
    Journal(JournalError),
}
