// Copyright (c) 2026 the Sarita project authors

//! The journal's record payloads (format in the module documentation of `journal`).

use super::JOURNAL_VERSION;
use crate::checkpoint::{CheckpointError, KeyframeId, RecordFault, SimulationKeyframe};
use crate::time::VirtualTime;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// One journalled change. `K` is `&SimulationKeyframe` when writing and `SimulationKeyframe` when reading.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Op<K> {
    /// The first record: the store when the journal was attached.
    Open {
        max_keyframes: u64,
        next_id: u64,
        keyframes: Vec<K>,
    },
    /// `record(keyframe)`.
    Insert {
        keyframe: K,
        evicted: Vec<KeyframeId>,
        next_id: u64,
    },
    /// `discard(after)`.
    Discard {
        after: VirtualTime,
        dropped: Vec<KeyframeId>,
        next_id: u64,
    },
    /// `clear()`.
    Clear {
        dropped: Vec<KeyframeId>,
        next_id: u64,
    },
}

#[derive(Serialize, Deserialize)]
struct Envelope<K> {
    v: u32,
    op: Op<K>,
}

/// Only the version, read first so that an unknown version is reported as such.
#[derive(Deserialize)]
struct Version {
    v: u32,
}

/// The payload of `op`.
pub(super) fn encode<T: Serialize, H: Serialize>(
    op: Op<&SimulationKeyframe<T, H>>,
) -> Result<Vec<u8>, CheckpointError> {
    let envelope = Envelope {
        v: JOURNAL_VERSION,
        op,
    };
    serde_json::to_vec(&envelope).map_err(|e| CheckpointError::Encoding(e.to_string()))
}

/// The payload of an insert (stored as a function pointer by a journal, whose store has no `Serialize` bound).
pub(super) fn encode_insert<T: Serialize, H: Serialize>(
    keyframe: &SimulationKeyframe<T, H>,
    evicted: &[KeyframeId],
    next_id: u64,
) -> Result<Vec<u8>, CheckpointError> {
    encode(Op::Insert {
        keyframe,
        evicted: evicted.to_vec(),
        next_id,
    })
}

/// Whether a keyframe's checksum matches (stored as a function pointer, like [`encode_insert`]).
pub(super) fn is_valid<T: Serialize, H: Serialize>(keyframe: &SimulationKeyframe<T, H>) -> bool {
    keyframe.is_valid_checksum()
}

/// The operation in a payload.
pub(super) fn decode<T: DeserializeOwned, H: DeserializeOwned>(
    payload: &[u8],
) -> Result<Op<SimulationKeyframe<T, H>>, RecordFault> {
    let version: Version =
        serde_json::from_slice(payload).map_err(|e| RecordFault::Malformed(e.to_string()))?;
    if version.v != JOURNAL_VERSION {
        return Err(RecordFault::UnsupportedVersion(version.v));
    }
    let envelope: Envelope<SimulationKeyframe<T, H>> =
        serde_json::from_slice(payload).map_err(|e| RecordFault::Malformed(e.to_string()))?;
    Ok(envelope.op)
}
