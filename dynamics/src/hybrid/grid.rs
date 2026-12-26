// Copyright (c) 2026 the Sarita project authors

//! The µs sample grid of a hybrid run, the step-size carrier between horizons and the µs roundings
//! (Swift `SimHybridGrid`, `SimHybridStepper`, `nearestMicros`, `ceilMicros`). Swift traps on a non-positive interval,
//! on `Int64` overflow and on converting NaN or a huge `Double`
//! to `Int64`; here each of those is `InvalidConfiguration`, and a NaN discrete schedule too.

use crate::error::DynError;
use crate::math::swift_max;
use crate::ode::Solver;

fn overflow(what: &str) -> DynError {
    DynError::InvalidConfiguration(format!("{what} overflows the µs range"))
}

/// `Int64(v)` for a whole `v`: `None` for NaN, infinities and values outside `i64` (Swift traps).
fn to_i64(v: f64) -> Option<i64> {
    // 2^63 is exact as an f64; every whole f64 in [-2^63, 2^63) fits.
    (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0)
        .contains(&v)
        .then_some(v as i64)
}

/// Sample `k` of the grid lies at `origin_micros + k · interval_micros` (Swift `SimHybridGrid`). A plain value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HybridGrid {
    origin_micros: i64,
    interval_micros: i64,
    origin_seconds: f64,
    interval_seconds: f64,
}

impl HybridGrid {
    /// The grid from `origin_micros` every `interval_micros`; an interval below 1 µs is an error (Swift
    /// precondition).
    pub fn new(origin_micros: i64, interval_micros: i64) -> Result<Self, DynError> {
        if interval_micros <= 0 {
            return Err(DynError::InvalidConfiguration(
                "Sample interval must be at least 1 µs".to_string(),
            ));
        }
        Ok(Self {
            origin_micros,
            interval_micros,
            origin_seconds: origin_micros as f64 / 1_000_000.0,
            interval_seconds: interval_micros as f64 / 1_000_000.0,
        })
    }

    /// The origin in µs.
    pub fn origin_micros(&self) -> i64 {
        self.origin_micros
    }

    /// The interval in µs.
    pub fn interval_micros(&self) -> i64 {
        self.interval_micros
    }

    /// The interval in seconds (`interval_micros / 1e6`).
    pub fn interval_seconds(&self) -> f64 {
        self.interval_seconds
    }

    /// Grid index of `micros`, or `None` off the grid (and where `micros - origin` overflows).
    pub fn sample_index(&self, micros: i64) -> Option<i64> {
        let offset = micros.checked_sub(self.origin_micros)?;
        (offset >= 0 && offset % self.interval_micros == 0).then(|| offset / self.interval_micros)
    }

    /// Seconds of `micros`: on grid points `origin + k · Δ` (the formula of `simulate`), elsewhere `micros / 1e6`.
    pub fn seconds(&self, micros: i64) -> f64 {
        match self.sample_index(micros) {
            Some(k) => self.origin_seconds + k as f64 * self.interval_seconds,
            None => micros as f64 / 1_000_000.0,
        }
    }

    /// Index of the first grid point after `micros` (0 before the origin).
    pub fn first_sample_after(&self, micros: i64) -> Result<i64, DynError> {
        let offset = micros
            .checked_sub(self.origin_micros)
            .ok_or_else(|| overflow("sample offset"))?;
        Ok(if offset < 0 {
            0
        } else {
            offset / self.interval_micros + 1
        })
    }

    /// µs of grid point `k`.
    pub fn micros_of_sample(&self, k: i64) -> Result<i64, DynError> {
        k.checked_mul(self.interval_micros)
            .and_then(|d| d.checked_add(self.origin_micros))
            .ok_or_else(|| overflow("sample time"))
    }
}

/// The integrator state a hybrid run carries from horizon to horizon: the adapted step size, not the FSAL stage
/// (Swift `SimHybridStepper`). A plain value; a keyframe stores `solver` and `step_size()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HybridStepper {
    /// The run's solver.
    pub solver: Solver,
    pub(crate) h: f64,
}

impl HybridStepper {
    /// A new run's stepper: the step starts at `max(initial_step, 1e-9)`.
    pub fn new(solver: Solver, initial_step: f64) -> Self {
        Self {
            solver,
            h: swift_max(initial_step, 1e-9),
        }
    }

    /// A stepper resuming from a keyframe with step size `step_size` (taken as is).
    pub fn resuming(solver: Solver, step_size: f64) -> Self {
        Self { solver, h: step_size }
    }

    /// The adapted step size.
    pub fn step_size(&self) -> f64 {
        self.h
    }
}

/// Swift `nearestMicros`: `+∞` is `i64::MAX`, `-∞` and negatives 0, others `round(max(0, s) · 1e6)`. NaN is an
/// error (Swift gives 0, so a NaN schedule is due at every instant); so is a value beyond `i64`.
pub fn nearest_micros(seconds: f64) -> Result<i64, DynError> {
    if seconds.is_nan() {
        return Err(DynError::InvalidConfiguration(
            "Discrete update time is NaN".to_string(),
        ));
    }
    if seconds.is_infinite() {
        return Ok(if seconds > 0.0 { i64::MAX } else { 0 });
    }
    let scaled = (swift_max(0.0, seconds) * 1_000_000.0).round();
    to_i64(scaled).ok_or_else(|| overflow("discrete update time"))
}

/// Swift `ceilMicros`: the smallest whole µs at or after `seconds`, a value within 1 ns of a µs counting as it.
pub fn ceil_micros(seconds: f64) -> Result<i64, DynError> {
    let scaled = seconds * 1_000_000.0;
    let nearest = scaled.round();
    let whole = if (scaled - nearest).abs() <= 1e-3 {
        nearest
    } else {
        scaled.ceil()
    };
    to_i64(whole).ok_or_else(|| overflow("crossing time"))
}
