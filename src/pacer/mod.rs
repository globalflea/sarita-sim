// Copyright (c) 2026 the Sarita project authors

//! The wall-clock pacer (feature `pacer`): maps virtual time to wall time at
//! a speed factor and drives a resumable simulation, outside the kernel. The kernel itself never reads a wall
//! clock; here the wall clock is injected ([`WallClock`]: [`SystemWallClock`] on `Instant` and `thread::sleep`,
//! [`ManualWallClock`] for exact tests).
//!
//! **What it drives.** Anything [`Paced`]: the event-list kernel through [`step_next`](crate::step_next)
//! ([`EventListTarget`]) and, with feature `hybrid`, the hybrid bridge through its sliced `run`
//! ([`HybridTarget`]). The pacer is a plain value and spawns no thread: the caller drives it with
//! [`Pacer::tick`] (non-blocking: release what the wall clock allows now, e.g. once per UI frame),
//! [`Pacer::step`] (Swift `stepNext`: wait for the next thing to be due, then do it) or [`Pacer::run_for`]
//! (sleep and release for a wall-time budget).
//!
//! **Modes** (Swift `PacingMode`): as fast as possible; paced at a speed factor (virtual time runs `speed` times
//! as fast as wall time); stepped at a frame rate (each later virtual instant takes one frame). The schedule is
//! anchored: wall deadlines are measured from an anchor (wall time, virtual time) set when pacing starts, the mode
//! changes, or the pacer resumes, so sleep overshoot and work do not accumulate as drift (Swift measures each
//! sleep from the call).
//!
//! **Stalls** (Swift's policy: lost time is not caught up). When the next thing due is more than
//! [`Pacer::stall_threshold`] late (the caller stopped ticking, the host slept, the simulation cannot keep up),
//! the schedule slips: it is re-anchored at the current wall time and the virtual time already released, so no
//! burst of overdue work follows. Lateness within the threshold is caught up.
//!
//! **Deviations from Swift.** A speed or frame rate that is not a finite number above 0 is a typed error, not as
//! fast as possible; `stop` exists and `is_running` means something; wall times are
//! ns, not rounded to µs; an event is taken only once time has reached it (through `step_next`);
//! nothing runs during a wait (`&mut`), so a wait releases only what it waited for.

mod driver;
#[cfg(feature = "hybrid")]
mod hybrid;
mod schedule;
mod target;
mod wall;

pub use driver::{DEFAULT_MAX_UNITS_PER_TICK, DEFAULT_STALL_THRESHOLD, Pacer};
#[cfg(feature = "hybrid")]
pub use hybrid::{DEFAULT_PACED_SLICE_STEPS, HybridTarget};
pub use target::{Advance, AdvanceOutcome, EventListError, EventListTarget, Paced};
pub use wall::{ManualWallClock, SystemWallClock, WallClock};

use crate::time::VirtualTime;
use thiserror::Error;

/// How virtual time advances relative to wall time (Swift `PacingMode`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PacingMode {
    /// No wall-clock throttling.
    AsFastAsPossible,
    /// Virtual time runs `speed` times as fast as wall time (2.0: twice as fast; 0.5: half speed).
    Paced {
        /// Virtual seconds per wall second, finite and above 0.
        speed: f64,
    },
    /// Each later virtual instant takes one frame of wall time (Swift: one frame per event in the future).
    Stepped {
        /// Frames per wall second, finite and above 0.
        frame_rate_hz: f64,
    },
}

impl PacingMode {
    /// Whether the mode's factor is usable.
    pub fn validate(self) -> Result<Self, InvalidPacingMode> {
        match self {
            Self::Paced { speed } if !(speed.is_finite() && speed > 0.0) => {
                Err(InvalidPacingMode::Speed(speed))
            }
            Self::Stepped { frame_rate_hz }
                if !(frame_rate_hz.is_finite() && frame_rate_hz > 0.0) =>
            {
                Err(InvalidPacingMode::FrameRate(frame_rate_hz))
            }
            mode => Ok(mode),
        }
    }
}

/// A pacing mode that cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum InvalidPacingMode {
    /// A speed factor that is not a finite number above 0.
    #[error("speed factor {0} is not a finite number above 0")]
    Speed(f64),
    /// A frame rate that is not a finite number above 0.
    #[error("frame rate {0} Hz is not a finite number above 0")]
    FrameRate(f64),
}

/// Where a pacer call left the simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaceStatus {
    /// Everything the wall clock allows is done; the next thing is due later.
    OnSchedule,
    /// The call's unit budget ran out with work still due (the next call continues).
    Behind,
    /// Work is due but the simulation's time does not move (a paused or capped clock).
    Held,
    /// Nothing is scheduled.
    Idle,
    /// The simulation's run is over.
    Finished,
    /// The pacer is paused; nothing was done.
    Paused,
    /// The pacer is stopped; nothing was done.
    Stopped,
}

/// What a pacer call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaceReport {
    /// How the call ended.
    pub status: PaceStatus,
    /// Units of work done (events dispatched, or run slices of the hybrid bridge).
    pub units: u64,
    /// The simulation's time after the call.
    pub reached: VirtualTime,
    /// Whether the schedule slipped (a stall) during the call.
    pub slipped: bool,
}
