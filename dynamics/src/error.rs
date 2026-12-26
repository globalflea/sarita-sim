// Copyright (c) 2026 the Sarita project authors

//! Typed errors of the dynamics engine: Swift's nine cases with Swift's
//! messages, plus [`DynError::Integration`] for the integrators' own failures and [`DynError::HorizonInPast`] for
//! the hybrid horizon. No `thiserror`: the crate is std-only.

use std::fmt;

use crate::ode::OdeError;

/// Errors returned by the dynamics engine.
#[derive(Debug, Clone, PartialEq)]
pub enum DynError {
    /// A variable (input, output, state or derivative) or port does not exist (Swift `unknownVariable`).
    UnknownVariable(String),
    /// A parameter does not exist (Swift `unknownParameter`).
    UnknownParameter(String),
    /// A system id, name or path does not exist, or a system is not where the call expects it (`unknownSystem`).
    UnknownSystem(String),
    /// A variable or parameter has another kind than the access expects (Swift `typeMismatch`).
    TypeMismatch(String),
    /// Buffer or variable shapes do not match (Swift `dimensionMismatch`).
    DimensionMismatch(String),
    /// A vector or matrix element index is outside `0..count` (Swift `indexOutOfBounds`).
    IndexOutOfBounds {
        /// Variable name.
        name: String,
        /// Index asked for (signed: Swift's `Int`, so `-1` is representable).
        index: i64,
        /// Number of elements.
        count: usize,
    },
    /// A connection carried `NaN` from its source variable (Swift `nanOutputFromSystem`).
    NanOutput(String),
    /// The model, a run argument or a snapshot is invalid (Swift `invalidConfiguration`).
    InvalidConfiguration(String),
    /// A configuration or data file could not be read (Swift `fileReadFailed`).
    FileReadFailed(String),
    /// An integrator failed (bad span, or a step that no longer advances time); no Swift counterpart.
    Integration(OdeError),
    /// A hybrid horizon ends before its start or before the simulation's current time (Swift's bridge throws
    /// `endBeforeStart` for the first; the engine did not check).
    HorizonInPast {
        /// Horizon start (µs).
        start_micros: i64,
        /// Horizon end (µs).
        end_micros: i64,
        /// The simulation's time when the horizon was asked for (seconds).
        now_seconds: f64,
    },
}

impl fmt::Display for DynError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVariable(m) => write!(f, "Unknown variable: {m}"),
            Self::UnknownParameter(m) => write!(f, "Unknown parameter: {m}"),
            Self::UnknownSystem(m) => write!(f, "Unknown system: {m}"),
            Self::TypeMismatch(m) => write!(f, "Type mismatch: {m}"),
            Self::DimensionMismatch(m) => write!(f, "Dimension mismatch: {m}"),
            Self::IndexOutOfBounds { name, index, count } => {
                write!(f, "Index {index} for '{name}' out of range (size {count})")
            }
            Self::NanOutput(m) => write!(f, "NaN output from connected variable '{m}'"),
            Self::InvalidConfiguration(m) => write!(f, "Invalid configuration: {m}"),
            Self::FileReadFailed(m) => write!(f, "Failed to read file at path: {m}"),
            Self::Integration(e) => write!(f, "Integration failed: {e}"),
            Self::HorizonInPast {
                start_micros,
                end_micros,
                now_seconds,
            } => write!(
                f,
                "Horizon end {end_micros} µs lies before its start {start_micros} µs or the current time {now_seconds} s"
            ),
        }
    }
}

impl std::error::Error for DynError {}

impl From<OdeError> for DynError {
    fn from(e: OdeError) -> Self {
        Self::Integration(e)
    }
}
