// Copyright (c) 2026 the Sarita project authors

//! A number in a scenario document: a JSON number, or the 16 lowercase hex digits of a double's bit pattern (the
//! encoding of the Swift-recorded fixtures, which also spells NaN and the infinities). Written back as a JSON number
//! when finite and as the hex form otherwise, so a document round-trips bit for bit.

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A double read exactly from a scenario document (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Num(pub f64);

impl Num {
    /// The value.
    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }
}

impl From<f64> for Num {
    fn from(value: f64) -> Self {
        Self(value)
    }
}

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() {
            serializer.serialize_f64(self.0)
        } else {
            serializer.serialize_str(&format!("{:016x}", self.0.to_bits()))
        }
    }
}

struct NumVisitor;

impl Visitor<'_> for NumVisitor {
    type Value = Num;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a number, or 16 hex digits of a double's bit pattern")
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Num, E> {
        Ok(Num(v))
    }

    #[allow(clippy::cast_precision_loss)] // JSON integers above 2^53 round as JSON readers do
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Num, E> {
        Ok(Num(v as f64))
    }

    #[allow(clippy::cast_precision_loss)]
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Num, E> {
        Ok(Num(v as f64))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Num, E> {
        if v.len() != 16 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(E::invalid_value(de::Unexpected::Str(v), &self));
        }
        u64::from_str_radix(v, 16)
            .map(|bits| Num(f64::from_bits(bits)))
            .map_err(|_| E::invalid_value(de::Unexpected::Str(v), &self))
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NumVisitor)
    }
}
