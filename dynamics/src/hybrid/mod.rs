// Copyright (c) 2026 the Sarita project authors

//! The interface a hybrid (DEVS + continuous) bridge drives. The bridge owns the clock and the event list; per boundary
//! it calls,
//! in Swift's order, [`Simulation::run_due_discrete_systems`](crate::Simulation::run_due_discrete_systems), [`Simulation::propagate_outputs`](crate::Simulation::propagate_outputs),
//! [`Simulation::observe_sample`](crate::Simulation::observe_sample), [`Simulation::next_discrete_update_micros`](crate::Simulation::next_discrete_update_micros), then integrates up to the next
//! event with [`Simulation::begin_horizon`](crate::Simulation::begin_horizon) and [`Simulation::advance_horizon`](crate::Simulation::advance_horizon).
//!
//! Swift integrates a horizon in one call and hands every inner grid sample to a closure that may end the horizon
//! there. Here a horizon is a value, [`Horizon`]: the integration state Swift keeps in locals (state vector, watcher
//! levels, FSAL stage, segment and position inside it). [`Simulation::advance_horizon`](crate::Simulation::advance_horizon) runs it until the end, a
//! watcher crossing, an inner sample (when asked to pause there) or a step budget, and returns which; calling it
//! again continues exactly where it stopped. So the bridge decides between calls (stop at a sample:
//! [`Simulation::stop_horizon_at_sample`](crate::Simulation::stop_horizon_at_sample); cancel: stop calling), no closure is stored or passed, and a snapshot
//! taken between calls plus a clone of the [`Horizon`] and [`HybridStepper`] replays the same continuation bit for
//! bit. Every type here is a plain owned value; the only borrows are the call's own arguments.

mod bridge;
mod crossing;
#[cfg(test)]
mod d11_tests;
mod grid;
mod horizon;
mod segment;

pub use grid::{HybridGrid, HybridStepper, ceil_micros, nearest_micros};

use crate::model::SystemId;
use crate::ode::{Ck54Work, Dopri5Step, Rk4Work};

/// Topology captured when a hybrid run begins (Swift `SimHybridModel`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HybridModel {
    pub(crate) all: Vec<SystemId>,
    pub(crate) continuous: Vec<SystemId>,
    pub(crate) discrete: Vec<SystemId>,
    pub(crate) leaves: Vec<(String, SystemId)>,
}

impl HybridModel {
    /// Top-level systems in order.
    pub fn all(&self) -> &[SystemId] {
        &self.all
    }

    /// Top-level systems that are not discrete leaves (their states are integrated).
    pub fn continuous(&self) -> &[SystemId] {
        &self.continuous
    }

    /// Discrete leaves at any depth, in traversal order.
    pub fn discrete(&self) -> &[SystemId] {
        &self.discrete
    }

    /// Every leaf with its `/`-separated path, depth first in registration order (watcher order for crossings).
    pub fn leaves(&self) -> &[(String, SystemId)] {
        &self.leaves
    }
}

/// A watcher's zero crossing that ended a horizon early, at `micros`: the first whole µs at which it had crossed
/// (Swift `SimStateCrossing`).
#[derive(Clone, Debug, PartialEq)]
pub struct StateCrossing {
    /// First µs at which the watcher had crossed; the model is synchronised there.
    pub micros: i64,
    /// Path of the leaf owning the watcher.
    pub system_path: String,
    /// Watched variable.
    pub variable: String,
    /// Threshold.
    pub threshold: f64,
    /// `true`: fired going above the threshold.
    pub is_greater: bool,
}

/// What [`Simulation::advance_horizon`](crate::Simulation::advance_horizon) may do besides integrating to the end. `Default`: neither pause nor limit,
/// which is Swift's `integrateHybridHorizon` with its default `onSample` (never stop).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HorizonLimits {
    /// Return after each inner grid sample is observed (Swift's `onSample` call point).
    pub pause_at_samples: bool,
    /// Return after this many step attempts in this call (the cancellation check between steps); `None`: no limit.
    pub max_steps: Option<u64>,
}

/// Why [`Simulation::advance_horizon`](crate::Simulation::advance_horizon) returned.
#[derive(Clone, Debug, PartialEq)]
pub enum HorizonStatus {
    /// The horizon reached its end; the model is synchronised there, not observed (Swift returns `nil`).
    Reached {
        /// The horizon end.
        micros: i64,
    },
    /// A watcher crossed: the horizon ends early at `crossing.micros`, the model synchronised there.
    Crossing(StateCrossing),
    /// Inner grid sample `k` at `micros` was observed (only with `pause_at_samples`). Continue with
    /// [`Simulation::advance_horizon`](crate::Simulation::advance_horizon) or end the horizon here with [`Simulation::stop_horizon_at_sample`](crate::Simulation::stop_horizon_at_sample).
    Sampled {
        /// The sample's µs.
        micros: i64,
        /// The sample's grid index.
        k: i64,
    },
    /// The step budget ran out between two steps; continue with [`Simulation::advance_horizon`](crate::Simulation::advance_horizon).
    Suspended {
        /// Integration time reached (seconds).
        seconds: f64,
    },
}

/// The integration state of one horizon (the locals of Swift's `integrateHybridHorizon` and `integrateSegment`).
/// Built by [`Simulation::begin_horizon`](crate::Simulation::begin_horizon); a plain value, so cloning it with a snapshot keeps a resumable point.
#[derive(Clone, Debug, PartialEq)]
pub struct Horizon {
    pub(crate) end_micros: i64,
    pub(crate) grid: HybridGrid,
    pub(crate) segment_start: i64,
    pub(crate) k: i64,
    pub(crate) x: Vec<f64>,
    pub(crate) levels: Vec<bool>,
    pub(crate) cached_k1: Vec<f64>,
    pub(crate) has_cached_k1: bool,
    /// Position inside an adaptive segment after a suspension.
    pub(crate) t: Option<f64>,
    /// The sample the horizon paused at: `(micros, seconds)`.
    pub(crate) paused_at: Option<(i64, f64)>,
    pub(crate) done: bool,
    /// Re-synchronise a clipped dp5 step whose `t + h` is not its end; `false` only in unit tests that
    /// show Swift's behaviour.
    pub(crate) resync_clipped: bool,
}

impl Horizon {
    /// The horizon's end in µs.
    pub fn end_micros(&self) -> i64 {
        self.end_micros
    }

    /// The start of the segment being integrated (the last grid point or event reached), in µs.
    pub fn segment_start_micros(&self) -> i64 {
        self.segment_start
    }

    /// Whether it reached its end, crossed, or was stopped at a sample.
    pub fn is_done(&self) -> bool {
        self.done
    }
}

/// Integrator buffers of the hybrid horizon, kept by the simulation (no allocation per step once sized).
#[derive(Clone, Debug, Default)]
pub(crate) struct HybridWork {
    pub(crate) rk4: Rk4Work,
    pub(crate) rk4_probe: Rk4Work,
    pub(crate) ck: Ck54Work,
    pub(crate) ck_probe: Ck54Work,
    pub(crate) step: Dopri5Step,
    pub(crate) interp: Vec<f64>,
    pub(crate) before: Vec<f64>,
    pub(crate) pack: Vec<f64>,
    pub(crate) after: Vec<bool>,
    pub(crate) now: Vec<bool>,
}
