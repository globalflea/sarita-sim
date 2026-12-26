// Copyright (c) 2026 the Sarita project authors

//! Scalar laws: a scalar evaluated at a virtual time with named state values, such as an arrival intensity
//! λ(t), a state-dependent delay, a hazard rate or an inverse-transform duration F⁻¹(u, t), and the draw of a
//! duration from such a law with the seeded generator.
//!
//! [`ScalarLaw`] is the kernel's contract; nothing here depends on an expression engine. Any plain value can
//! implement it: a struct with fields, a table.
//! The duration draw is the Swift implementation's `sampleDuration` as a
//! provided method, so every law samples the same way and consumes the same draws:
//!
//! 1. `u` and `u2` are two `next_f64` draws, each clamped to `[1e-12, 1 − 1e-12]` (always two draws, whatever the
//!    law uses: domain rule 6, alignment);
//! 2. `z = sqrt(−2 ln u) · cos(2π u2)` (Box–Muller; `ln` and `cos` are the platform's);
//! 3. the law is evaluated at the time with the state plus `u` and `z` (they replace state values of those names);
//! 4. the seconds are clamped below at 0 and converted as Swift's `VirtualTime.seconds(_:)`: `round(s · 1e6)`
//!    microseconds ([`VirtualTime::from_secs_f64`]). Where Swift traps (a result above about 9.2e12 s; here above
//!    the range of [`VirtualTime`], about 1.8e10 s) the draw is a [`SampleError::Duration`] error.

use crate::error::SimError;
use crate::time::VirtualTime;
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::BTreeMap;
use thiserror::Error;

/// Named state values passed to a law (Swift's `[String: Double]`); ordered, so iteration never depends on a hash.
pub type LawState = BTreeMap<String, f64>;

/// The lower clamp of the uniform draws (Swift's `1e-12`); the upper one is `1 − 1e-12`.
pub const LAW_UNIFORM_CLAMP: f64 = 1e-12;

/// The state name of the uniform variate in a duration draw.
pub const LAW_UNIFORM: &str = "u";

/// The state name of the standard normal variate in a duration draw.
pub const LAW_NORMAL: &str = "z";

/// Why a duration could not be drawn from a law.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum SampleError<E> {
    /// The law's evaluation failed.
    #[error("the law could not be evaluated: {0}")]
    Law(E),
    /// The law's value is not a duration: NaN or infinite (`InvalidTime`), or too large for a [`VirtualTime`]
    /// (`TimeOverflow`, where Swift traps).
    #[error("the law's value is not a duration: {0}")]
    Duration(SimError),
}

/// A scalar evaluated at a virtual time with named state values.
pub trait ScalarLaw {
    /// The law's own error.
    type Error;

    /// The law's value at `time` with `state`.
    ///
    /// # Errors
    /// The law's own error, for whatever the law cannot evaluate.
    fn evaluate(&self, time: VirtualTime, state: &LawState) -> Result<f64, Self::Error>;

    /// Draws a duration from the law at `time` (Swift's `sampleDuration`, the module's steps 1 to 4): two draws
    /// from `rng`, the law evaluated with `u` and `z` added to `state`, the seconds clamped at 0 and rounded to
    /// whole microseconds.
    ///
    /// # Errors
    /// [`SampleError::Law`] when the evaluation fails; [`SampleError::Duration`] when the value is not finite or
    /// does not fit in a [`VirtualTime`]. The generator has moved by two draws either way.
    fn sample_duration(
        &self,
        time: VirtualTime,
        state: &LawState,
        rng: &mut Xoshiro256StarStar,
    ) -> Result<VirtualTime, SampleError<Self::Error>> {
        let enriched = with_variates(state, draw_law_variates(rng));
        let seconds = self.evaluate(time, &enriched).map_err(SampleError::Law)?;
        duration_from_seconds(seconds).map_err(SampleError::Duration)
    }
}

/// Swift's two draws for a duration: `(u, z)`, `u` uniform in `[1e-12, 1 − 1e-12]` and `z` standard normal by
/// Box–Muller on a second clamped uniform. Consumes exactly two `next_f64` draws.
pub fn draw_law_variates(rng: &mut Xoshiro256StarStar) -> (f64, f64) {
    let u = clamp_uniform(rng.next_f64());
    let u2 = clamp_uniform(rng.next_f64());
    let z = (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
    (u, z)
}

/// `state` with `u` and `z` set (Swift's `enrichedState`).
#[must_use]
pub fn with_variates(state: &LawState, (u, z): (f64, f64)) -> LawState {
    let mut enriched = state.clone();
    enriched.insert(LAW_UNIFORM.to_string(), u);
    enriched.insert(LAW_NORMAL.to_string(), z);
    enriched
}

/// Swift's `max(1e-12, min(1.0 - 1e-12, x))`.
fn clamp_uniform(x: f64) -> f64 {
    LAW_UNIFORM_CLAMP.max((1.0 - LAW_UNIFORM_CLAMP).min(x))
}

/// Swift's `.seconds(max(0.0, seconds))`: a negative value is zero; the rest is rounded to whole microseconds,
/// halves away from zero.
///
/// # Errors
/// `SimError::InvalidTime` for NaN or ±infinity (Swift: NaN is zero after `max`, +infinity traps; a law of this
/// crate never returns either), `SimError::TimeOverflow` when the value does not fit (Swift traps from about
/// 9.2e12 s, this crate's range ends at about 1.8e10 s).
pub fn duration_from_seconds(seconds: f64) -> Result<VirtualTime, SimError> {
    if !seconds.is_finite() {
        return Err(SimError::InvalidTime(format!(
            "a duration must be finite, got {seconds}"
        )));
    }
    VirtualTime::from_secs_f64(seconds.max(0.0))
}
