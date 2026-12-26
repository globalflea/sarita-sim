// Copyright (c) 2026 the Sarita project authors

//! Bit-exact `f64` values in an event's description: `"f64:"` followed by the lower-case hexadecimal bit patterns
//! without leading zeros, separated by commas.

use crate::event::SimEvent;

const PREFIX: &str = "f64:";

/// The description carrying `values` exactly (NaN payloads, ±∞ and −0.0 included).
#[must_use]
pub fn encode_hybrid_values(values: &[f64]) -> String {
    let parts: Vec<String> = values
        .iter()
        .map(|v| format!("{:x}", v.to_bits()))
        .collect();
    format!("{PREFIX}{}", parts.join(","))
}

/// The values encoded in `description` by [`encode_hybrid_values`], or `None` if it was not written that way
/// (no prefix, or a part that is not a hexadecimal `u64`). `"f64:"` alone is the empty list.
#[must_use]
pub fn decode_hybrid_values(description: &str) -> Option<Vec<f64>> {
    let body = description.strip_prefix(PREFIX)?;
    if body.is_empty() {
        return Some(Vec::new());
    }
    body.split(',')
        .map(|part| {
            // Swift's `UInt64(_:radix:)` takes an optional leading `+`, as `from_str_radix` does; neither takes
            // an empty string.
            u64::from_str_radix(part, 16).ok().map(f64::from_bits)
        })
        .collect()
}

impl SimEvent {
    /// An event whose description carries `values` bit-exactly (Swift `schedule(…, values:)`).
    #[must_use]
    pub fn with_values(tag: impl Into<String>, values: &[f64]) -> Self {
        Self::new(tag, encode_hybrid_values(values))
    }

    /// The values scheduled with [`SimEvent::with_values`] (or a context's `schedule_values`), bit-exact; `None`
    /// if the description was not written that way (Swift `hybridValues`).
    #[must_use]
    pub fn hybrid_values(&self) -> Option<Vec<f64>> {
        decode_hybrid_values(&self.description)
    }
}
