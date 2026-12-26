// Copyright (c) 2026 the Sarita project authors

use crate::error::SimError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, Sub};

/// Deterministic virtual simulation timestamp represented in integer ticks.
/// Default base unit: nanoseconds (1 tick = 1 ns).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct VirtualTime {
    ticks: u64,
}

impl VirtualTime {
    pub const ZERO: Self = Self { ticks: 0 };
    pub const MAX: Self = Self { ticks: u64::MAX };

    /// Creates a new `VirtualTime` from discrete ticks.
    #[inline]
    pub const fn from_ticks(ticks: u64) -> Self {
        Self { ticks }
    }

    /// Returns the raw ticks value.
    #[inline]
    pub const fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Creates `VirtualTime` from integer seconds with overflow check.
    pub fn from_secs(secs: u64) -> Result<Self, SimError> {
        secs.checked_mul(1_000_000_000)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Creates `VirtualTime` from integer milliseconds with overflow check.
    pub fn from_millis(millis: u64) -> Result<Self, SimError> {
        millis
            .checked_mul(1_000_000)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Creates `VirtualTime` from integer microseconds with overflow check.
    pub fn from_micros(micros: u64) -> Result<Self, SimError> {
        micros
            .checked_mul(1_000)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Checked addition for virtual time offset.
    pub fn checked_add(&self, offset: Self) -> Result<Self, SimError> {
        self.ticks
            .checked_add(offset.ticks)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Checked subtraction for virtual time.
    pub fn checked_sub(&self, other: Self) -> Result<Self, SimError> {
        self.ticks
            .checked_sub(other.ticks)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Creates `VirtualTime` from floating-point seconds, rounded to the nearest whole microsecond as Swift's
    /// `VirtualTime.seconds(_:)` does: `round(seconds * 1e6)` microseconds, halves away from zero.
    ///
    /// Returns `SimError::InvalidTime` for a negative, NaN or infinite value and `SimError::TimeOverflow` when the
    /// result does not fit. `-0.0` is zero.
    pub fn from_secs_f64(seconds: f64) -> Result<Self, SimError> {
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(SimError::InvalidTime(format!(
                "seconds must be finite and >= 0, got {seconds}"
            )));
        }
        Self::from_micros_f64((seconds * 1_000_000.0).round())
    }

    /// A whole, non-negative, finite microsecond count as a time; `TimeOverflow` if it does not fit.
    fn from_micros_f64(micros: f64) -> Result<Self, SimError> {
        // 2^64: every f64 below it converts to u64 exactly, without saturation.
        if micros >= 18_446_744_073_709_551_616.0 {
            return Err(SimError::TimeOverflow);
        }
        Self::from_micros(micros as u64)
    }

    /// Multiplies by a non-negative factor, rounding the scaled microsecond count to the nearest whole microsecond
    /// as Swift's `VirtualTime * Double` does. The result is always a whole number of microseconds.
    ///
    /// Returns `SimError::InvalidTime` for a negative, NaN or infinite factor and `SimError::TimeOverflow` when the
    /// result does not fit.
    pub fn scaled(&self, factor: f64) -> Result<Self, SimError> {
        if !factor.is_finite() || factor < 0.0 {
            return Err(SimError::InvalidTime(format!(
                "scale factor must be finite and >= 0, got {factor}"
            )));
        }
        // A whole-microsecond time scales its exact microsecond count (Swift's operand); a finer time scales its
        // fractional microsecond count.
        let micros = if self.is_whole_micros() {
            self.as_micros() as f64
        } else {
            self.ticks as f64 / 1_000.0
        };
        Self::from_micros_f64((micros * factor).round())
    }

    /// Checked multiplication by an integer factor; `TimeOverflow` on overflow.
    pub fn checked_mul(&self, factor: u64) -> Result<Self, SimError> {
        self.ticks
            .checked_mul(factor)
            .map(Self::from_ticks)
            .ok_or(SimError::TimeOverflow)
    }

    /// Saturating addition.
    #[inline]
    pub const fn saturating_add(&self, offset: Self) -> Self {
        Self {
            ticks: self.ticks.saturating_add(offset.ticks),
        }
    }

    /// Whole microseconds (the unit of scenario files and traces), rounded down.
    #[inline]
    pub const fn as_micros(&self) -> u64 {
        self.ticks / 1_000
    }

    /// Whole milliseconds, rounded down.
    #[inline]
    pub const fn as_millis(&self) -> u64 {
        self.ticks / 1_000_000
    }

    /// Whether the time is a whole number of microseconds (Swift's unit).
    #[inline]
    // `u64::is_multiple_of` needs Rust 1.87; the modulo keeps the crate building on older stable toolchains.
    #[allow(clippy::manual_is_multiple_of)]
    pub const fn is_whole_micros(&self) -> bool {
        self.ticks % 1_000 == 0
    }

    /// The time as `HH:MM:SS.mmm` (milliseconds rounded down), the form used in reports and messages.
    #[must_use]
    pub fn clock_string(&self) -> String {
        let millis = self.ticks / 1_000_000;
        let seconds = millis / 1_000;
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            seconds / 3_600,
            (seconds % 3_600) / 60,
            seconds % 60,
            millis % 1_000
        )
    }

    /// The time in seconds, as a floating-point number.
    #[inline]
    pub fn as_secs_f64(&self) -> f64 {
        self.ticks as f64 / 1_000_000_000.0
    }

    /// Returns the elapsed time since `earlier`, or `TimeOverflow` if `self < earlier`.
    pub fn duration_since(&self, earlier: Self) -> Result<Self, SimError> {
        self.checked_sub(earlier)
    }
}

/// `a + b` **saturates** at [`VirtualTime::MAX`] instead of failing. Kept for downstream callers; kernel code must use
/// [`VirtualTime::checked_add`], which returns `SimError::TimeOverflow`.
impl Add for VirtualTime {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        self.saturating_add(rhs)
    }
}

/// `a - b` **saturates** at [`VirtualTime::ZERO`] instead of failing. Kept for downstream callers; kernel code must
/// use [`VirtualTime::checked_sub`], which returns `SimError::TimeOverflow`.
impl Sub for VirtualTime {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::from_ticks(self.ticks.saturating_sub(rhs.ticks))
    }
}

impl fmt::Display for VirtualTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}ns", self.ticks)
    }
}
