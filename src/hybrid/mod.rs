// Copyright (c) 2026 the Sarita project authors

//! The hybrid bridge (feature `hybrid`; Swift `HybridSimulation`, `Hybrid/`): a continuous/discrete model of the
//! dynamics crate ([`Simulation`]) run together with the DEVS kernel ([`SimulationClock`],
//! [`FutureEventList`]) on one µs clock, in Swift's superdense order at every boundary: events due now, discrete
//! updates due now, the sample, the keyframe, then the next horizon up to the earliest of the run's end, the next
//! event, the next discrete update and the next keyframe, which a watcher crossing may end early as a state event.
//!
//! **Ownership.** [`HybridSimulation`] is a plain owned value (`Send`, no lifetime): it owns the model, the clock,
//! the event list and the keyframes. Everything else is lent per call: the choice oracle (`&mut dyn ChoiceOracle`),
//! the handlers (`&mut impl HybridHandler<E>`, which see a [`HybridContext`]) and the observer
//! (`Option<&mut dyn HybridRunObserver<E>>`). Nothing is stored between calls but plain data.
//!
//! **Slices.** A run takes an optional step budget ([`HybridRunRequest`]) and returns
//! [`HybridRunStatus::Suspended`] when it is spent, or [`HybridRunStatus::Paused`] where Swift would wait for a
//! paused clock; calling [`HybridSimulation::run`] again with the same request continues it exactly where it
//! stopped (bit for bit the uninterrupted run). Cancelling is not calling again; [`HybridSimulation::cancel`] drops
//! the suspended run.
//!
//! **Deviations from Swift** (decided for the port):
//! - The oracle is always present (`&mut dyn ChoiceOracle`; a plain `Xoshiro256StarStar` is one), so Swift's
//!   `noOracle` cases do not arise and every keyframe holds a generator.
//! - A paused clock does not block: the call returns `Paused` where Swift awaits `waitUntilRunning` (before a
//!   dispatch, before a horizon, before the clock moves to its end). A scrub's replay ignores the pause, as Swift.
//! - Swift's `alreadyRunning` exists only between slices: a run with another request, a scrub or a keyframe
//!   capture while a run is suspended or paused (`&mut self` rules out the rest).
//! - Times must be whole µs (`NotWholeMicros`): the request's times, the clock at a run's start,
//!   every event the bridge dispatches, plans with or schedules.
//! - The context can also cancel events (deferred, in order with the schedules; the trace spec has no cancel, so
//!   a traced run that cancels is marked unsupported), and `schedule` returns the id the event will get.
//! - State events go to [`HybridHandler::on_state_event`], whose default is `on_event` (Swift has one handler).
//! - The clock check of a dispatch comes before the event is popped.
//!
//! **Keyframes and scrub**. A keyframe is a [`HybridKeyframe`] (`SimulationKeyframe<SimEvent,
//! HybridKeyframeState>`): the kernel parts (clock, event list, generator, choice index) in the keyframe's own
//! fields, the model snapshot and run position (grid, solver, step size, last sample and keyframe index) as `H`. It
//! is captured at Swift's keyframe points (after a boundary's sample) and by [`HybridSimulation::capture_keyframe`].
//! [`HybridSimulation::scrub`] restores the clock and the event list through the kernel's `TimelineScrubber` (which
//! holds the bridge's store for the call), the model and the oracle beside it, and replays with the run loop;
//! a scrub to t leaves the state of a fresh run stopped at t. Deviations: the scrub takes a step budget like a run
//! (`Suspended`, continued by scrubbing to the same target); a run state with a zero interval is a typed error; event
//! ids after a scrub are new (an event list never reissues an id; Swift's are random UUIDs).
//!
//! [`Simulation`]: sarita_sim_dynamics::Simulation
//! [`SimulationClock`]: crate::SimulationClock
//! [`FutureEventList`]: crate::FutureEventList

mod advance;
mod boundary;
mod bridge;
mod clock;
mod context;
mod error;
mod handler;
mod horizon;
mod keyframe;
mod scrub;
mod scrub_trace;
mod session;
mod settle;
mod summary;
pub mod trace;
mod values;

pub use bridge::HybridSimulation;
pub use context::HybridContext;
pub use error::HybridError;
pub use handler::{HybridHandler, HybridRunObserver, NoHandler};
pub use keyframe::{HybridKeyframe, HybridKeyframeState, HybridRunState};
pub use summary::HybridRunSummary;
pub use values::{decode_hybrid_values, encode_hybrid_values};

pub use sarita_sim_dynamics;

use crate::time::VirtualTime;
use sarita_sim_dynamics::Solver;

/// Tag of the events scheduled for watcher zero crossings; the description is `"<system path>.<variable>"`.
pub const STATE_EVENT_TAG: &str = "STATE_EVENT";

/// Priority of state events, so they precede other events at the same µs.
pub const STATE_EVENT_PRIORITY: i32 = -1_000;

/// Swift's default `sameInstantLimit`.
pub const DEFAULT_SAME_INSTANT_LIMIT: usize = 10_000;

/// What [`HybridSimulation::run`] is asked to do (Swift `run(until:sampleInterval:solver:keyframeInterval:)`) and
/// how much of it per call (`max_steps`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HybridRunRequest {
    /// The run's end (capped at the clock's `max_duration`). A whole µs.
    pub until: VirtualTime,
    /// The sample grid's interval, at least 1 µs, a whole µs.
    pub sample_interval: VirtualTime,
    /// The solver (Swift's default: RK4).
    pub solver: Solver,
    /// Capture a keyframe every this long on a grid anchored at the run's start (a whole µs, at least 1 µs).
    pub keyframe_interval: Option<VirtualTime>,
    /// The step budget of one call: handler steps (an event or a discrete update) plus integration step attempts.
    /// When it is spent the call returns [`HybridRunStatus::Suspended`]. `None`: no limit. Not part of the run's
    /// identity: the slices of one run may use different budgets.
    pub max_steps: Option<u64>,
}

impl HybridRunRequest {
    /// A run to `until` sampled every `sample_interval`, RK4, no keyframes, no step budget.
    #[must_use]
    pub fn new(until: VirtualTime, sample_interval: VirtualTime) -> Self {
        Self {
            until,
            sample_interval,
            solver: Solver::rk4(),
            keyframe_interval: None,
            max_steps: None,
        }
    }

    /// The same request with `solver`.
    #[must_use]
    pub fn with_solver(mut self, solver: Solver) -> Self {
        self.solver = solver;
        self
    }

    /// The same request with a keyframe every `interval`.
    #[must_use]
    pub fn with_keyframes(mut self, interval: VirtualTime) -> Self {
        self.keyframe_interval = Some(interval);
        self
    }

    /// The same request with a step budget per call.
    #[must_use]
    pub fn with_max_steps(mut self, max_steps: u64) -> Self {
        self.max_steps = Some(max_steps);
        self
    }

    /// Whether `other` asks for the same run (everything but the step budget).
    pub(crate) fn same_run(&self, other: &Self) -> bool {
        self.until == other.until
            && self.sample_interval == other.sample_interval
            && self.solver == other.solver
            && self.keyframe_interval == other.keyframe_interval
    }
}

/// How a call of [`HybridSimulation::run`] or [`HybridSimulation::scrub`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HybridRunStatus {
    /// The run (or the scrub's replay) finished: it reached its end or a handler or observer stopped it.
    Finished(HybridRunSummary),
    /// The step budget is spent; call again with the same request to continue.
    Suspended {
        /// The bridge's time (the boundary or horizon start it is at).
        at: VirtualTime,
    },
    /// The clock is paused where the bridge has to move it (Swift waits there); resume the clock and call again.
    Paused {
        /// The bridge's time.
        at: VirtualTime,
    },
}

impl HybridRunStatus {
    /// The summary of a finished run, `None` while it is suspended or paused.
    #[must_use]
    pub fn finished(&self) -> Option<&HybridRunSummary> {
        match self {
            Self::Finished(summary) => Some(summary),
            _ => None,
        }
    }
}
