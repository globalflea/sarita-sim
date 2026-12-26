// Copyright (c) 2026 the Sarita project authors

//! The checked clock advance (TLC `_ExternalClock`).

use super::advance::time_of;
use super::bridge::HybridSimulation;
use super::error::HybridError;

impl HybridSimulation {
    /// Moves the clock from the bridge's time `from` to `to`. Returns `false`, changing nothing, while the clock
    /// is paused and this is not a scrub's replay (Swift waits there; the run returns `Paused`). Otherwise the
    /// clock must still read `from`, or something else moved it: `ClockDesync` rather than a backwards move. A
    /// replay advances the clock even while it is paused. A clock that does not reach `to` (a cap below it) is
    /// `ClockDesync` too.
    pub(crate) fn advance_clock<E>(
        &mut self,
        from: i64,
        to: i64,
        replaying: bool,
    ) -> Result<bool, HybridError<E>> {
        if !replaying && self.clock.is_paused() {
            return Ok(false);
        }
        let expected = time_of(from)?;
        let read = self.clock.now();
        if read != expected {
            return Err(HybridError::ClockDesync {
                expected,
                actual: read,
            });
        }
        let target = time_of(to)?;
        let reached = if replaying {
            self.clock.advance_ignoring_pause(target)?
        } else {
            self.clock.advance_to(target)?
        };
        if reached != target {
            return Err(HybridError::ClockDesync {
                expected: target,
                actual: reached,
            });
        }
        Ok(true)
    }
}
