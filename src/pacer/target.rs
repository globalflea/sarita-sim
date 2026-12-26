// Copyright (c) 2026 the Sarita project authors

//! What the pacer drives: a resumable simulation that can be moved up to a virtual time in bounded slices
//! ([`Paced`]), and its event-list implementation ([`EventListTarget`]), which takes events through the kernel's
//! [`step_next`] (an event is popped only once time has reached it).

use crate::error::SimError;
use crate::event::{EventId, Scheduled};
use crate::fel::FutureEventList;
use crate::scheduler::{TimeSource, inject_now, step_next};
use crate::time::VirtualTime;
use thiserror::Error;

/// How a call of [`Paced::advance_to`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvanceOutcome {
    /// Everything due at or before the target is done; something is scheduled later.
    Reached,
    /// The unit budget is spent with work still due at or before the target.
    BudgetSpent,
    /// Work is due but time does not move (a paused or capped time source).
    Held,
    /// Nothing is scheduled at all (an event list that ran empty).
    Idle,
    /// The simulation's run is over (a hybrid run reached its end or was stopped).
    Finished,
}

/// What a call of [`Paced::advance_to`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Advance {
    /// Units of work done: events dispatched (event list) or run slices (hybrid bridge).
    pub units: u64,
    /// Why the call returned.
    pub outcome: AdvanceOutcome,
}

/// A simulation the pacer can drive: it is moved forward in virtual time in bounded slices and keeps its own
/// state between calls, so a call can stop anywhere and the next one continues (bit for bit an unpaced run).
pub trait Paced {
    /// The simulation's own error.
    type Error;

    /// The virtual time the simulation has reached.
    fn now(&self) -> VirtualTime;

    /// The next virtual time at which the simulation does something (its next event, or for the hybrid bridge
    /// also its next sample), `None` when nothing is left to do.
    fn next_stop(&self) -> Option<VirtualTime>;

    /// Does everything due at or before `target`, at most `max_units` units of work.
    fn advance_to(&mut self, target: VirtualTime, max_units: u64) -> Result<Advance, Self::Error>;
}

/// An error of an [`EventListTarget`].
#[derive(Debug, Clone, PartialEq, Error)]
pub enum EventListError<E> {
    /// The time source refused a move (an event due before the current time).
    #[error(transparent)]
    Time(#[from] SimError),
    /// The event handler failed.
    #[error("event handler failed: {0}")]
    Handler(E),
}

/// The event-list kernel as a paced simulation: a time source, a future event list and a handler that each
/// dispatched event is given to (with the list, to schedule follow-ups). Events are taken with [`step_next`].
pub struct EventListTarget<S, T, H> {
    time: S,
    fel: FutureEventList<T>,
    handler: H,
    dispatched: u64,
}

impl<S, T, H, E> EventListTarget<S, T, H>
where
    S: TimeSource,
    H: FnMut(&Scheduled<T>, &mut FutureEventList<T>) -> Result<(), E>,
{
    /// A target over `time` and `fel`, dispatching to `handler`.
    pub fn new(time: S, fel: FutureEventList<T>, handler: H) -> Self {
        Self {
            time,
            fel,
            handler,
            dispatched: 0,
        }
    }

    /// The time source.
    pub fn time(&self) -> &S {
        &self.time
    }

    /// The time source, mutably (pause it, cap it).
    pub fn time_mut(&mut self) -> &mut S {
        &mut self.time
    }

    /// The event list.
    pub fn fel(&self) -> &FutureEventList<T> {
        &self.fel
    }

    /// The event list, mutably (schedule from outside).
    pub fn fel_mut(&mut self) -> &mut FutureEventList<T> {
        &mut self.fel
    }

    /// Events dispatched so far.
    pub fn dispatched(&self) -> u64 {
        self.dispatched
    }

    /// Schedules `payload` at the time source's current time, after every event pending there at this priority
    /// (Swift `SimulationPacer.injectLiveStimulus`, a human-in-the-loop action).
    pub fn inject_now(&mut self, priority: i32, payload: T) -> EventId {
        inject_now(&self.time, &mut self.fel, priority, payload)
    }

    /// The time source, the event list and the handler.
    pub fn into_parts(self) -> (S, FutureEventList<T>, H) {
        (self.time, self.fel, self.handler)
    }
}

impl<S, T, H, E> Paced for EventListTarget<S, T, H>
where
    S: TimeSource,
    H: FnMut(&Scheduled<T>, &mut FutureEventList<T>) -> Result<(), E>,
{
    type Error = EventListError<E>;

    fn now(&self) -> VirtualTime {
        self.time.now()
    }

    fn next_stop(&self) -> Option<VirtualTime> {
        self.fel.next_due()
    }

    fn advance_to(&mut self, target: VirtualTime, max_units: u64) -> Result<Advance, Self::Error> {
        let mut units = 0;
        loop {
            let outcome = match self.fel.next_due() {
                None => AdvanceOutcome::Idle,
                Some(due) if due > target => AdvanceOutcome::Reached,
                Some(_) if units >= max_units => AdvanceOutcome::BudgetSpent,
                Some(_) => match step_next(&mut self.time, &mut self.fel)? {
                    None => AdvanceOutcome::Held,
                    Some(event) => {
                        (self.handler)(&event, &mut self.fel).map_err(EventListError::Handler)?;
                        self.dispatched += 1;
                        units += 1;
                        continue;
                    }
                },
            };
            return Ok(Advance { units, outcome });
        }
    }
}
