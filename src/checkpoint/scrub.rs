// Copyright (c) 2026 the Sarita project authors

//! Scrubbing: restore the nearest keyframe at or before a target, then replay the events due up to it.

use super::TimelineScrubber;
use super::scrub_types::{ReplayContext, ReplayError, ScrubError, ScrubResult, ScrubTargets};
use crate::choice::ChoiceOracle;
use crate::event::Scheduled;
use crate::fel::FutureEventList;
use crate::time::VirtualTime;
use sarita_core::algorithms::Xoshiro256StarStar;
use serde::Serialize;

impl<T: Clone + Serialize, H: Clone + Serialize> TimelineScrubber<T, H> {
    /// Scrubs to `target`: restores the nearest keyframe at or before it ([`TimelineScrubber::restore`]), then pops
    /// every event due at or before `target` in order, advancing the clock to it first (even while paused:
    /// [`crate::SimulationClock::advance_ignoring_pause`]), and calls `handler` with the event and a
    /// [`ReplayContext`] whose generator is the keyframe's (`None` if it has none), so draws repeat the original run;
    /// finally advances the clock to `target` (capped by the clock's `max_duration`). With a cap the replay stops at
    /// it: an event due after the cap stays pending and the result's time is the cap, as in a fresh run
    /// ([`crate::step_next`]). The scrub never pauses or resumes the clock: whatever the handler or the
    /// user set is the state it ends in.
    ///
    /// Errors: `NoPrecedingKeyframe`, the restore's errors (nothing changed), `Clock` for an event due before the
    /// clock (the event stays pending), or the handler's error. After the restore a failure does not roll back (as in
    /// Swift): the clock, event list and resources are left where the replay stopped, the failed event already
    /// popped and handled.
    pub fn scrub<E, F>(
        &mut self,
        target: VirtualTime,
        targets: &mut ScrubTargets<'_, T>,
        handler: F,
    ) -> Result<ScrubResult, ReplayError<E>>
    where
        F: FnMut(
            Scheduled<T>,
            &mut ReplayContext<'_, '_, T, Option<Xoshiro256StarStar>>,
        ) -> Result<(), E>,
    {
        let keyframe = self
            .store
            .nearest_keyframe(target)
            .cloned()
            .ok_or(ScrubError::NoPrecedingKeyframe { target })?;
        let mut rng = self.restore(&keyframe, targets)?;
        let time = replay(target, targets, &mut rng, |fel, _| Ok(fel.pop()), handler)?;
        Ok(ScrubResult { time, rng })
    }

    /// [`TimelineScrubber::scrub`] for a run that decides and draws through `oracle` (Swift
    /// `scrub(to:oracle:choosingTies:eventHandler:)`): the keyframe's generator goes into the oracle, an oracle that
    /// counts its choices is repositioned to the keyframe's choice index (a recording truncates its log there, a
    /// replay continues from that entry), and the handler decides and draws through the oracle, so the choices after
    /// the keyframe are recorded (or checked) again exactly as the original run made them. With `choosing_ties` the
    /// replay pops with [`FutureEventList::pop_choosing_ties`]; it must match how the original run popped.
    ///
    /// Errors before anything changes: `NoPrecedingKeyframe`, `KeyframeWithoutGenerator`,
    /// `KeyframeWithoutChoiceIndex`, the oracle's reposition error (`Choice`), the restore's errors. The oracle is
    /// repositioned on a copy that replaces it only once the kernel is restored, so on those errors it is unchanged
    /// too. Later errors (a tie-break decision, `Clock`, the handler's) do not roll back.
    pub fn scrub_with_oracle<O, E, F>(
        &mut self,
        target: VirtualTime,
        targets: &mut ScrubTargets<'_, T>,
        oracle: &mut O,
        choosing_ties: bool,
        mut handler: F,
    ) -> Result<ScrubResult, ReplayError<E>>
    where
        O: ChoiceOracle + Clone,
        F: FnMut(Scheduled<T>, &mut ReplayContext<'_, '_, T, O>) -> Result<(), E>,
    {
        let replay = OracleReplay {
            target,
            oracle,
            choosing_ties,
        };
        self.scrub_with_oracle_rewinding(
            replay,
            targets,
            &mut (),
            |_, _| {},
            |_, event, ctx| handler(event, ctx),
        )
    }

    /// [`TimelineScrubber::scrub_with_oracle`] with state `M` kept beside the kernel (a trace monitor): `rewind`
    /// takes it to the restored keyframe's time once the kernel is restored (it cannot fail, so the caller checks
    /// beforehand that it can rewind), and `handler` sees it with every replayed event.
    pub(crate) fn scrub_with_oracle_rewinding<O, E, M, R, F>(
        &mut self,
        replay_of: OracleReplay<'_, O>,
        targets: &mut ScrubTargets<'_, T>,
        state: &mut M,
        rewind: R,
        mut handler: F,
    ) -> Result<ScrubResult, ReplayError<E>>
    where
        O: ChoiceOracle + Clone,
        M: ?Sized,
        R: FnOnce(&mut M, VirtualTime),
        F: FnMut(&mut M, Scheduled<T>, &mut ReplayContext<'_, '_, T, O>) -> Result<(), E>,
    {
        let OracleReplay {
            target,
            oracle,
            choosing_ties,
        } = replay_of;
        let keyframe = self
            .store
            .nearest_keyframe(target)
            .cloned()
            .ok_or(ScrubError::NoPrecedingKeyframe { target })?;
        if keyframe.rng.is_none() {
            return Err(ScrubError::KeyframeWithoutGenerator { id: keyframe.id }.into());
        }
        let mut restored = oracle.clone();
        if restored.choice_index().is_some() {
            let index = keyframe
                .choice_index
                .ok_or(ScrubError::KeyframeWithoutChoiceIndex { id: keyframe.id })?;
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            restored.reposition(index).map_err(ScrubError::from)?;
        }
        let generator = self
            .check(&keyframe, targets)?
            .ok_or(ScrubError::KeyframeWithoutGenerator { id: keyframe.id })?;
        self.apply(&keyframe, targets)?;
        rewind(&mut *state, keyframe.virtual_time);
        *restored.generator() = generator;
        *oracle = restored;

        let pop = |fel: &mut FutureEventList<T>, oracle: &mut O| {
            if choosing_ties {
                fel.pop_choosing_ties(oracle).map_err(ScrubError::from)
            } else {
                Ok(fel.pop())
            }
        };
        let time = replay(target, targets, oracle, pop, |event, ctx| {
            handler(state, event, ctx)
        })?;
        Ok(ScrubResult {
            time,
            rng: Some(oracle.generator().clone()),
        })
    }
}

/// What an oracle scrub replays: its target, the run's oracle and how it pops ties.
pub(crate) struct OracleReplay<'o, O> {
    pub(crate) target: VirtualTime,
    pub(crate) oracle: &'o mut O,
    pub(crate) choosing_ties: bool,
}

/// The replay loop shared by both scrubs: for each event due at or before `target`, advance the clock to it, pop and
/// handle it; stop at an event the clock cannot reach (its cap), leaving it pending; then advance to `target`.
/// Returns the time reached (the target, or the cap if lower).
fn replay<T, G, E, P, F>(
    target: VirtualTime,
    targets: &mut ScrubTargets<'_, T>,
    generator: &mut G,
    mut pop: P,
    mut handler: F,
) -> Result<VirtualTime, ReplayError<E>>
where
    P: FnMut(&mut FutureEventList<T>, &mut G) -> Result<Option<Scheduled<T>>, ScrubError>,
    F: FnMut(Scheduled<T>, &mut ReplayContext<'_, '_, T, G>) -> Result<(), E>,
{
    while let Some(due) = targets.fel.peek().map(|event| event.time) {
        if due > target {
            break;
        }
        // Time first, as a fresh run's `step_next` does: a clock capped before the event leaves it pending
        // (Swift pops it and handles it at the cap).
        let reached = targets
            .clock
            .advance_ignoring_pause(due)
            .map_err(ScrubError::from)?;
        if reached != due {
            break;
        }
        let Some(event) = pop(targets.fel, generator)? else {
            break;
        };
        handler(event, &mut ReplayContext::new(targets, generator))
            .map_err(ReplayError::Handler)?;
    }
    let reached = targets
        .clock
        .advance_ignoring_pause(target)
        .map_err(ScrubError::from)?;
    Ok(reached)
}
