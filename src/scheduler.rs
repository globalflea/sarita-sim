// Copyright (c) 2026 the Sarita project authors

//! The deterministic part of Swift's `SimulationPacer`: take the next event from a list and move time to it.
//!
//! The caller owns the clock and the list. Nothing here sleeps or reads the wall clock: pacing against real time
//! (Swift's paced and stepped modes) lives outside the kernel, as a [`TimeSource`] of its own.

use crate::clock::SimulationClock;
use crate::error::SimError;
use crate::event::{EventId, Scheduled};
use crate::fel::FutureEventList;
use crate::time::VirtualTime;

/// Where a run gets its time (shaped like Sarita Arena's `TimeSource`). [`SimulationClock`] is the virtual
/// implementation: it jumps straight to the target.
pub trait TimeSource {
    /// The current time.
    fn now(&self) -> VirtualTime;

    /// Moves time towards `target` and returns the time reached, which may be earlier than `target` (a cap, or a
    /// live source woken early). Moving backwards is `SimError::NonMonotonicTime`.
    fn advance_to(&mut self, target: VirtualTime) -> Result<VirtualTime, SimError>;

    /// Whether time is held: a step then does nothing. `false` unless the source can pause.
    fn is_paused(&self) -> bool {
        false
    }
}

impl TimeSource for SimulationClock {
    fn now(&self) -> VirtualTime {
        SimulationClock::now(self)
    }

    fn advance_to(&mut self, target: VirtualTime) -> Result<VirtualTime, SimError> {
        SimulationClock::advance_to(self, target)
    }

    fn is_paused(&self) -> bool {
        SimulationClock::is_paused(self)
    }
}

/// Takes the next event: moves time to its due time and removes it from the list (Swift `stepNext` in
/// as-fast-as-possible mode).
///
/// Returns `Ok(None)` and changes nothing while time is paused or the list is empty, and also when time stops
/// short of the event (a clock capped before it): the event stays pending instead of firing early (Swift fires it at
/// the cap). An event due before the current time is `SimError::NonMonotonicTime`, not a silent
/// rewind; the event stays pending.
pub fn step_next<T, S>(
    time: &mut S,
    fel: &mut FutureEventList<T>,
) -> Result<Option<Scheduled<T>>, SimError>
where
    S: TimeSource + ?Sized,
{
    if time.is_paused() {
        return Ok(None);
    }
    let Some(due) = fel.next_due() else {
        return Ok(None);
    };
    let now = time.now();
    if due < now {
        return Err(SimError::NonMonotonicTime {
            target: due.ticks(),
            current: now.ticks(),
        });
    }
    if time.advance_to(due)? != due {
        return Ok(None);
    }
    Ok(fel.pop())
}

/// Schedules `payload` at the current time (Swift `injectLiveStimulus`): it comes after every event already
/// pending at this time and priority.
pub fn inject_now<T, S>(
    time: &S,
    fel: &mut FutureEventList<T>,
    priority: i32,
    payload: T,
) -> EventId
where
    S: TimeSource + ?Sized,
{
    fel.schedule(time.now(), priority, payload)
}
