// Copyright (c) 2026 the Sarita project authors

//! Opt-in tie-break exploration: the order of events tied on `(time, priority)` as a choice point.

use super::FutureEventList;
use crate::choice::{ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint};
use crate::event::{EventId, Scheduled};
use crate::time::VirtualTime;

/// The site of a tie-break among events at `time` with `priority`: `t=<µs>µs/p=<priority>` when the time is a
/// whole microsecond (Swift's form), `t=<ns>ns/p=<priority>` otherwise.
#[must_use]
pub fn tie_break_site(time: VirtualTime, priority: i32) -> String {
    if time.is_whole_micros() {
        format!("t={}µs/p={priority}", time.as_micros())
    } else {
        format!("t={}ns/p={priority}", time.ticks())
    }
}

impl<T> FutureEventList<T> {
    /// Removes and returns the next event, letting `oracle` pick among the events tied with the head on
    /// `(time, priority)` (Swift `FutureEventList.pop(choosingTiesWith:)`).
    ///
    /// With more than one tied event it asks a [`ChoiceKind::TieBreak`] point at [`tie_break_site`] with one
    /// outcome per tied event in sequence order; outcome k takes the k-th, the natural outcome 0 is the first
    /// scheduled, so an oracle that keeps it pops exactly as [`FutureEventList::pop`] does. One event: no choice
    /// point. The other tied events stay pending with their sequence numbers.
    ///
    /// On an error of the oracle, or an outcome out of range, every event stays pending and the error is
    /// returned (as in Swift, where the outcome is validated with the oracle's index of that choice).
    pub fn pop_choosing_ties(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Option<Scheduled<T>>, ChoiceError> {
        let Some(head) = self.peek() else {
            return Ok(None);
        };
        let (time, priority) = (head.time, head.priority);
        let tied: Vec<EventId> = self.tied_with_head().map(|entry| entry.id).collect();
        if tied.len() < 2 {
            return Ok(self.pop());
        }
        let point = ChoicePoint::new(
            ChoiceKind::TieBreak,
            tie_break_site(time, priority),
            tied.len(),
        );
        let chosen = oracle.choose(&point, 0)?;
        let index = oracle.choice_index().and_then(|count| count.checked_sub(1));
        point.validate(chosen, index)?;
        match tied.get(chosen) {
            Some(&id) => Ok(self.take(id)),
            // `validate` checked `chosen < tied.len()`, so this is not reached.
            None => Err(ChoiceError::OutcomeOutOfRange {
                index,
                point,
                outcome: chosen,
            }),
        }
    }
}
