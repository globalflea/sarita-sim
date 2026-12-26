// Copyright (c) 2026 the Sarita project authors

use thiserror::Error;

/// Error types for discrete event simulation.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SimError {
    #[error("Time overflow during virtual time operation")]
    TimeOverflow,

    #[error("Invalid time value: {0}")]
    InvalidTime(String),

    #[error("Non-monotonic time advancement: target {target:?} < current {current:?}")]
    NonMonotonicTime { target: u64, current: u64 },

    #[error("Simulation clock is paused")]
    ClockPaused,

    #[error("Simulation clock is already running")]
    ClockAlreadyRunning,

    #[error("Event {0} not found in future event list")]
    EventNotFound(u64),

    #[error("Resource exhausted or unavailable: {0}")]
    ResourceUnavailable(String),

    #[error("Invalid checkpoint state: {0}")]
    InvalidCheckpoint(String),
}
