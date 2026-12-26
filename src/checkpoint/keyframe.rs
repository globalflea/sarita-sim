// Copyright (c) 2026 the Sarita project authors

//! The keyframe: the state of a simulation at one virtual time, sealed with an Adler-32 checksum.

use super::{CheckpointError, KeyframeId, NoHybridState};
use crate::choice_log::RngSnapshot;
use crate::clock::ClockSnapshot;
use crate::fel::FutureEventListSnapshot;
use crate::queueing::ResourceSnapshot;
use crate::time::VirtualTime;
use sarita_core::hashing::Adler32;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Everything a keyframe holds except its checksum: the input of [`SimulationKeyframe::create`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyframeParts<T, H = NoHybridState> {
    /// The keyframe's identity (never reused).
    pub id: KeyframeId,
    /// The virtual time the keyframe was captured at.
    pub virtual_time: VirtualTime,
    /// The capture's sequence number (increasing over a run).
    pub sequence_number: u64,
    /// The clock.
    pub clock: ClockSnapshot,
    /// The pending events.
    pub fel: FutureEventListSnapshot<T>,
    /// The resources, by resource id.
    pub resources: BTreeMap<String, ResourceSnapshot>,
    /// The run's generator, if it has one.
    pub rng: Option<RngSnapshot>,
    /// Domain state as text, by key.
    pub custom_state: BTreeMap<String, String>,
    /// How many choices the run's oracle had made, for oracles that count them.
    pub choice_index: Option<u64>,
    /// The hybrid (continuous and bridge) state, defined by the hybrid bridge.
    pub hybrid: Option<H>,
}

impl<T, H> KeyframeParts<T, H> {
    /// Parts with the required fields; no resources, generator, custom state, choice index or hybrid state.
    #[must_use]
    pub fn new(
        id: KeyframeId,
        virtual_time: VirtualTime,
        sequence_number: u64,
        clock: ClockSnapshot,
        fel: FutureEventListSnapshot<T>,
    ) -> Self {
        Self {
            id,
            virtual_time,
            sequence_number,
            clock,
            fel,
            resources: BTreeMap::new(),
            rng: None,
            custom_state: BTreeMap::new(),
            choice_index: None,
            hybrid: None,
        }
    }
}

/// A verifiable checkpoint of a simulation (Swift `SimulationKeyframe`), generic over the event payload `T` and
/// the hybrid state `H`. Serialisable as a whole (checksum included) when `T` and `H` are.
///
/// **Checksum.** Adler-32 (RFC 1950) over the canonical encoding of every field except `checksum`, the id
/// included (Swift leaves its UUID out): compact JSON (`serde_json`) of the fields in this order: `id`,
/// `virtual_time`, `sequence_number`, `clock`, `fel`, `resources`, `rng`, `custom_state`, `choice_index`, `hybrid`.
/// Maps are `BTreeMap`s, so keys come in order; the resources' doubles are bit patterns ([`crate::exact`]), so NaN,
/// ±∞ and −0.0 are covered exactly. `T` and `H` contribute their serde form. The encoding is not byte-compatible
/// with Swift's JSON.
///
/// **Exact doubles.** A keyframe must restore every double bit for bit. Payload (`T`) and hybrid-state (`H`) types
/// **must** encode each `f64` with `#[serde(with = "crate::exact")]` (or `crate::exact::option`): `serde_json` writes
/// a plain NaN or ±∞ as `null`, so the keyframe would neither restore it nor tell it apart in the checksum. The
/// built-in snapshot types do this already; `tests/test_scrubber_exact.rs` fails if any of them writes `null` for a
/// non-finite value.
///
/// The fields are public, as Swift's memberwise initialiser is: a keyframe built or changed by hand keeps its old
/// checksum, and [`SimulationKeyframe::is_valid_checksum`] reports the difference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulationKeyframe<T, H = NoHybridState> {
    /// The keyframe's identity (never reused).
    pub id: KeyframeId,
    /// The virtual time the keyframe was captured at.
    pub virtual_time: VirtualTime,
    /// The capture's sequence number.
    pub sequence_number: u64,
    /// The clock.
    pub clock: ClockSnapshot,
    /// The pending events.
    pub fel: FutureEventListSnapshot<T>,
    /// The resources, by resource id.
    pub resources: BTreeMap<String, ResourceSnapshot>,
    /// The run's generator, if any.
    pub rng: Option<RngSnapshot>,
    /// Domain state as text, by key.
    pub custom_state: BTreeMap<String, String>,
    /// How many choices the run's oracle had made, if it counts them.
    pub choice_index: Option<u64>,
    /// The hybrid state, if any.
    pub hybrid: Option<H>,
    /// Adler-32 of the canonical encoding of the other fields.
    pub checksum: u32,
}

/// The checksummed fields, borrowed, in canonical order.
#[derive(Serialize)]
struct Canonical<'a, T, H> {
    id: KeyframeId,
    virtual_time: VirtualTime,
    sequence_number: u64,
    clock: &'a ClockSnapshot,
    fel: &'a FutureEventListSnapshot<T>,
    resources: &'a BTreeMap<String, ResourceSnapshot>,
    rng: &'a Option<RngSnapshot>,
    custom_state: &'a BTreeMap<String, String>,
    choice_index: Option<u64>,
    hybrid: &'a Option<H>,
}

impl<T: Serialize, H: Serialize> SimulationKeyframe<T, H> {
    /// Seals `parts` with the checksum of their canonical encoding. `CheckpointError::Encoding` if the encoding
    /// fails; a checksum is never computed over partial data.
    pub fn create(parts: KeyframeParts<T, H>) -> Result<Self, CheckpointError> {
        let mut keyframe = Self {
            id: parts.id,
            virtual_time: parts.virtual_time,
            sequence_number: parts.sequence_number,
            clock: parts.clock,
            fel: parts.fel,
            resources: parts.resources,
            rng: parts.rng,
            custom_state: parts.custom_state,
            choice_index: parts.choice_index,
            hybrid: parts.hybrid,
            checksum: 0,
        };
        keyframe.checksum = Adler32::checksum(&keyframe.canonical_bytes()?);
        Ok(keyframe)
    }

    /// The canonical encoding the checksum covers (see the type's documentation).
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, CheckpointError> {
        let canonical = Canonical {
            id: self.id,
            virtual_time: self.virtual_time,
            sequence_number: self.sequence_number,
            clock: &self.clock,
            fel: &self.fel,
            resources: &self.resources,
            rng: &self.rng,
            custom_state: &self.custom_state,
            choice_index: self.choice_index,
            hybrid: &self.hybrid,
        };
        serde_json::to_vec(&canonical).map_err(|error| CheckpointError::Encoding(error.to_string()))
    }

    /// Whether the checksum matches the fields; `false` also when they cannot be encoded.
    #[must_use]
    pub fn is_valid_checksum(&self) -> bool {
        self.canonical_bytes()
            .is_ok_and(|bytes| Adler32::checksum(&bytes) == self.checksum)
    }
}
