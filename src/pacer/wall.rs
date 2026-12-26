// Copyright (c) 2026 the Sarita project authors

//! The wall clock the pacer reads and sleeps on, injected as a trait: the real one on `std::time::Instant` and
//! `std::thread::sleep`, and a manual one whose time moves only when told to (tests: exact, no real sleeping).

use std::time::{Duration, Instant};

/// A monotonic wall clock. Times are offsets from the clock's own origin.
pub trait WallClock {
    /// The current wall time.
    fn now(&self) -> Duration;

    /// Blocks until `deadline` (returns at once if it has passed). A real clock may wake late, never early.
    fn sleep_until(&mut self, deadline: Duration);
}

/// The real wall clock: `Instant` for the time, `thread::sleep` for the waits. Its origin is its creation.
#[derive(Debug, Clone, Copy)]
pub struct SystemWallClock {
    origin: Instant,
}

impl SystemWallClock {
    /// A clock whose origin is now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemWallClock {
    fn default() -> Self {
        Self::new()
    }
}

impl WallClock for SystemWallClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep_until(&mut self, deadline: Duration) {
        let now = self.now();
        if deadline > now {
            std::thread::sleep(deadline - now);
        }
    }
}

/// A wall clock moved by hand: `sleep_until` jumps to the deadline at once and records the wait, so a paced run
/// is exact and instantaneous in tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManualWallClock {
    now: Duration,
    slept: Duration,
    sleeps: usize,
}

impl ManualWallClock {
    /// A clock at its origin.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves the clock forward by `by` (time passing outside the pacer: work, a stall, a frame).
    pub fn advance(&mut self, by: Duration) {
        self.now = self.now.saturating_add(by);
    }

    /// Moves the clock to `to` if that is later; a monotonic clock never goes back.
    pub fn advance_to(&mut self, to: Duration) {
        self.now = self.now.max(to);
    }

    /// Total time spent in `sleep_until`.
    #[must_use]
    pub fn slept(&self) -> Duration {
        self.slept
    }

    /// How many `sleep_until` calls actually waited.
    #[must_use]
    pub fn sleeps(&self) -> usize {
        self.sleeps
    }
}

impl WallClock for ManualWallClock {
    fn now(&self) -> Duration {
        self.now
    }

    fn sleep_until(&mut self, deadline: Duration) {
        if deadline > self.now {
            self.slept = self.slept.saturating_add(deadline - self.now);
            self.sleeps += 1;
            self.now = deadline;
        }
    }
}

impl<C: WallClock + ?Sized> WallClock for &mut C {
    fn now(&self) -> Duration {
        (**self).now()
    }

    fn sleep_until(&mut self, deadline: Duration) {
        (**self).sleep_until(deadline);
    }
}
