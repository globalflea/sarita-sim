// Copyright (c) 2026 the Sarita project authors

//! The simulation clock: virtual time that only moves when the simulation moves it.

use crate::error::SimError;
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};

/// How [`SimulationClock::step`] moves the clock (Swift `SimulationClockMode`). Default: event-driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum SimulationClockMode {
    /// A step is one second (Swift's `step()` in `.eventDriven`); a run moves the clock to each event's time.
    #[default]
    EventDriven,
    /// A step is one quantum (Swift `.stepped(quantum:)`).
    Stepped {
        /// The step.
        quantum: VirtualTime,
    },
}

/// A monotonic virtual clock. It never reads the wall clock; time passes only through [`SimulationClock::advance_to`]
/// and the operations built on it.
///
/// Optional state, off by default so [`SimulationClock::new`] behaves as before: a `max_duration` cap (advancing and
/// seeking clamp to it, as in Swift) and a pause flag (advancing while paused does nothing, as in Swift; a scrub's
/// replay uses [`SimulationClock::advance_ignoring_pause`]). As in Swift the clock also holds a
/// [`SimulationClockMode`] (what [`SimulationClock::step`] does) and a speed multiplier. The speed multiplier is
/// stored and carried by snapshots only: nothing in the kernel reads it, and the pacer (feature `pacer`) has its own
/// speed, `PacingMode::Paced { speed }`, which validates it; a caller that wants the clock's value
/// paces with `PacingMode::Paced { speed: clock.speed_multiplier() }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimulationClock {
    now: VirtualTime,
    max_duration: Option<VirtualTime>,
    paused: bool,
    mode: SimulationClockMode,
    /// The speed multiplier's bit pattern (so the clock stays `Eq`).
    speed_bits: u64,
}

impl Default for SimulationClock {
    fn default() -> Self {
        Self {
            now: VirtualTime::ZERO,
            max_duration: None,
            paused: false,
            mode: SimulationClockMode::EventDriven,
            speed_bits: 1.0f64.to_bits(),
        }
    }
}

/// The clock's state, for keyframes. [`SimulationClock::restore`] restores `time` (clamped to the restoring clock's
/// own cap), `mode` and `speed_multiplier`; `paused` and `max_duration` are informational (the clock keeps its own
/// pause state, as Swift does, and its own cap). Equality compares `speed_multiplier` by bit pattern. A default
/// `mode` and a speed of 1 are not serialised, so keyframes of a default clock encode (and checksum) as before.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ClockSnapshot {
    /// The virtual time.
    pub time: VirtualTime,
    /// Whether the clock was paused when the snapshot was taken.
    pub paused: bool,
    /// The cap of the clock the snapshot was taken from, if any (informational).
    pub max_duration: Option<VirtualTime>,
    /// The clock's mode.
    #[serde(default, skip_serializing_if = "is_event_driven")]
    pub mode: SimulationClockMode,
    /// The clock's speed multiplier.
    #[serde(
        default = "unit_speed",
        skip_serializing_if = "is_unit_speed",
        with = "crate::exact"
    )]
    pub speed_multiplier: f64,
}

fn is_event_driven(mode: &SimulationClockMode) -> bool {
    *mode == SimulationClockMode::EventDriven
}

fn unit_speed() -> f64 {
    1.0
}

fn is_unit_speed(speed: &f64) -> bool {
    speed.to_bits() == 1.0f64.to_bits()
}

impl PartialEq for ClockSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.time == other.time
            && self.paused == other.paused
            && self.max_duration == other.max_duration
            && self.mode == other.mode
            && self.speed_multiplier.to_bits() == other.speed_multiplier.to_bits()
    }
}

impl Eq for ClockSnapshot {}

impl SimulationClock {
    /// A clock at time zero, without a cap, not paused, event-driven, speed 1.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A clock at time zero whose time never goes past `max_duration`.
    #[must_use]
    pub fn with_max_duration(max_duration: VirtualTime) -> Self {
        Self {
            max_duration: Some(max_duration),
            ..Self::default()
        }
    }

    /// Swift's `init(initialTime:mode:speedMultiplier:maxDuration:)`: not paused. The initial time is clamped to the
    /// cap (Swift sets it as given, so a later advance can move its clock backwards).
    #[must_use]
    pub fn configured(
        initial_time: VirtualTime,
        mode: SimulationClockMode,
        speed_multiplier: f64,
        max_duration: Option<VirtualTime>,
    ) -> Self {
        let mut clock = Self {
            max_duration,
            mode,
            speed_bits: speed_multiplier.to_bits(),
            ..Self::default()
        };
        clock.now = clock.clamped(initial_time);
        clock
    }

    /// The clock's mode.
    #[must_use]
    pub fn mode(&self) -> SimulationClockMode {
        self.mode
    }

    /// Sets the clock's mode (Swift `setMode`); the time does not change.
    pub fn set_mode(&mut self, mode: SimulationClockMode) {
        self.mode = mode;
    }

    /// The speed multiplier (default 1): stored for the pacer, never read by the kernel (see [`SimulationClock`]).
    #[must_use]
    pub fn speed_multiplier(&self) -> f64 {
        f64::from_bits(self.speed_bits)
    }

    /// Sets the speed multiplier, any value, as Swift does (the pacer validates it when it paces with it).
    pub fn set_speed_multiplier(&mut self, speed: f64) {
        self.speed_bits = speed.to_bits();
    }

    /// Advances by the mode's step (Swift `step()`): one second event-driven, the quantum when stepped; otherwise as
    /// [`SimulationClock::tick`] (clamped, a no-op while paused, `TimeOverflow` past the end of time).
    pub fn step(&mut self) -> Result<VirtualTime, SimError> {
        let delta = match self.mode {
            SimulationClockMode::EventDriven => VirtualTime::from_ticks(1_000_000_000),
            SimulationClockMode::Stepped { quantum } => quantum,
        };
        self.tick(delta)
    }

    /// The current virtual time.
    #[must_use]
    pub fn now(&self) -> VirtualTime {
        self.now
    }

    /// The cap on the clock's time, if any.
    #[must_use]
    pub fn max_duration(&self) -> Option<VirtualTime> {
        self.max_duration
    }

    /// Moves the clock forward to `target`, clamped to the cap. Moving backwards is `NonMonotonicTime` and leaves
    /// the clock unchanged. While paused it does nothing and returns the current time (as Swift does).
    pub fn advance_to(&mut self, target: VirtualTime) -> Result<VirtualTime, SimError> {
        if self.paused {
            return Ok(self.now);
        }
        self.advance_ignoring_pause(target)
    }

    /// Moves the clock forward to `target` whether or not it is paused (a scrub's replay); otherwise as
    /// [`SimulationClock::advance_to`]: clamped to the cap, `NonMonotonicTime` when moving backwards.
    pub fn advance_ignoring_pause(&mut self, target: VirtualTime) -> Result<VirtualTime, SimError> {
        if target < self.now {
            return Err(SimError::NonMonotonicTime {
                target: target.ticks(),
                current: self.now.ticks(),
            });
        }
        self.now = self.clamped(target);
        Ok(self.now)
    }

    /// Advances by `delta` (see [`SimulationClock::advance_to`]: clamped, a no-op while paused). `TimeOverflow` if
    /// `now + delta` does not fit.
    pub fn tick(&mut self, delta: VirtualTime) -> Result<VirtualTime, SimError> {
        let target = self.now.checked_add(delta)?;
        self.advance_to(target)
    }

    /// Sets the clock to `time` (clamped to the cap), forwards or backwards: an explicit rewind, for restoring an
    /// earlier state. Works while paused.
    pub fn seek(&mut self, time: VirtualTime) {
        self.now = self.clamped(time);
    }

    /// Pauses the clock: [`SimulationClock::advance_to`] and [`SimulationClock::tick`] do nothing until resumed.
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resumes a paused clock.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Whether the clock is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// The clock's time, pause flag, cap, mode and speed multiplier.
    #[must_use]
    pub fn snapshot(&self) -> ClockSnapshot {
        ClockSnapshot {
            time: self.now,
            paused: self.paused,
            max_duration: self.max_duration,
            mode: self.mode,
            speed_multiplier: self.speed_multiplier(),
        }
    }

    /// Restores the time, the mode and the speed multiplier from `snapshot`, as Swift's `restore(from:)` does, and
    /// keeps the pause state (the snapshot's `paused` is informational, as in Swift). Unlike Swift the time is
    /// clamped to this clock's own cap, which is fixed at construction (the snapshot's `max_duration` is
    /// informational): Swift sets the time as given, past its cap if the snapshot came from a clock with a larger one,
    /// and its next advance then moves the clock backwards to the cap.
    pub fn restore(&mut self, snapshot: &ClockSnapshot) {
        self.now = self.clamped(snapshot.time);
        self.mode = snapshot.mode;
        self.speed_bits = snapshot.speed_multiplier.to_bits();
    }

    /// Back to time zero and not paused; the cap, the mode and the speed multiplier are kept (as in Swift).
    pub fn reset(&mut self) {
        self.now = VirtualTime::ZERO;
        self.paused = false;
    }

    fn clamped(&self, time: VirtualTime) -> VirtualTime {
        match self.max_duration {
            Some(cap) if time > cap => cap,
            _ => time,
        }
    }
}
