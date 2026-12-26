// Copyright (c) 2026 the Sarita project authors

//! Queueing: capacity-constrained resources ([`SimulationResource`], Swift `SimulationResource`), their metrics
//! ([`QueuingMetrics`]) and their snapshots ([`ResourceSnapshot`]).
//!
//! Units follow Swift: the Little's-law integrals are in microsecond units (`∫ Q(t) dt` with `dt` in µs) as `f64`.
//! Rust times are nanoseconds; an interval converts to µs as its whole microseconds plus the sub-microsecond rest
//! divided by 1000, so for whole-µs times (all Swift times) the value is Swift's `Double(Int64 µs)` exactly.

mod metrics;
mod resource;
mod snapshot;

pub use metrics::{DEFAULT_LITTLES_LAW_TOLERANCE, QueuingMetrics};
pub use resource::SimulationResource;
pub use snapshot::{ActiveLease, QueuedRequest, ResourceSnapshot};

use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// The identity of a requester (a job, customer or entity), chosen by the caller. A resource holds or queues each
/// requester at most once.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct RequesterId(pub u64);

impl RequesterId {
    /// The raw value.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RequesterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "requester {}", self.0)
    }
}

/// Misuse of a [`SimulationResource`]. Every operation that returns one leaves the resource unchanged.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ResourceError {
    /// A resource needs at least one server (Swift traps).
    #[error("resource capacity must be at least 1")]
    ZeroCapacity,

    /// An operation at a time before the resource's last update (Swift skips the integrals and later traps on a
    /// negative duration). Rewinding is an explicit [`SimulationResource::restore`].
    #[error("non-monotonic resource time: target {target}ns < last update {current}ns")]
    NonMonotonicTime {
        /// The time asked for, in ns.
        target: u64,
        /// The resource's last update time, in ns.
        current: u64,
    },

    /// A request by a requester that already holds or waits for the resource (Swift overwrites the lease or
    /// queues it twice).
    #[error("{0} already holds or waits for the resource")]
    AlreadyPresent(RequesterId),

    /// A release by a requester that does not hold the resource (Swift returns `nil`).
    #[error("{0} does not hold the resource")]
    NotHolder(RequesterId),

    /// A cumulative time no longer fits in a `VirtualTime`.
    #[error("cumulative resource time overflow")]
    TimeOverflow,

    /// A snapshot that no resource could have produced, or one of another resource.
    #[error("invalid resource snapshot: {0}")]
    InvalidSnapshot(String),
}

/// `time` in microseconds as `f64`: the whole microseconds exactly (Swift's `Double(Int64)`), plus the
/// sub-microsecond rest.
pub(crate) fn micros_f64(time: VirtualTime) -> f64 {
    let ticks = time.ticks();
    let whole = (ticks / 1_000) as f64;
    let rest = ticks % 1_000;
    if rest == 0 {
        whole
    } else {
        whole + rest as f64 / 1_000.0
    }
}

/// `time` in seconds as Swift's `asSeconds` computes it (`Double(µs) / 1e6`), from [`micros_f64`].
pub(crate) fn secs_f64(time: VirtualTime) -> f64 {
    micros_f64(time) / 1_000_000.0
}
