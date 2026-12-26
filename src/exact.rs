// Copyright (c) 2026 the Sarita project authors

//! Exact `f64` serialisation: a double is stored as its IEEE-754 bit pattern (a `u64`), so NaN payloads, ±∞, −0.0
//! and subnormals survive any serde format, JSON included (serde_json writes NaN and ±∞ as `null`, which neither
//! round-trips nor tells NaN from ∞).
//!
//! Use it on a field with `#[serde(with = "sarita_sim::exact")]` (inside the crate, `"crate::exact"`), or on
//! an `Option<f64>` with `#[serde(with = "sarita_sim::exact::option")]`. Payload types of keyframes
//! ([`crate::SimulationKeyframe`]) should store their doubles this way: the checksum is computed over a serde
//! encoding, and a plain `f64` NaN would be encoded as `null`, like ±∞.

use serde::{Deserialize, Deserializer, Serializer};

/// Serialises `value` as its bit pattern.
pub fn serialize<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u64(value.to_bits())
}

/// Deserialises a double written by [`serialize`].
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    u64::deserialize(deserializer).map(f64::from_bits)
}

/// The same for `Option<f64>`: `None` is the format's none, `Some(x)` the bit pattern of `x`.
pub mod option {
    use serde::{Deserialize, Deserializer, Serializer};

    /// Serialises `value` as an optional bit pattern.
    pub fn serialize<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(x) => serializer.serialize_some(&x.to_bits()),
            None => serializer.serialize_none(),
        }
    }

    /// Deserialises an optional double written by [`serialize`].
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<f64>, D::Error> {
        Option::<u64>::deserialize(deserializer).map(|bits| bits.map(f64::from_bits))
    }
}

/// Whether two doubles have the same bit pattern (NaN equals itself, 0.0 differs from −0.0): the equality the
/// exact encoding preserves.
#[must_use]
pub fn same_bits(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}
