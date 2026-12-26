// Copyright (c) 2026 the Sarita project authors

//! Scrubbing a hybrid run: restore the nearest
//! keyframe at or before the target through the [`TimelineScrubber`] (clock and event list), the model and the
//! oracle beside it, drop the later keyframes, and re-run the bridge with the same handlers up to the target.

use super::advance::micros_of;
use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::handler::{HybridHandler, HybridRunObserver};
use super::keyframe::{HybridKeyframe, HybridKeyframeState};
use super::session::Session;
use super::trace::{HybridScrubTraceCall, HybridScrubTraceRecord};
use super::{HybridRunRequest, HybridRunStatus};
use crate::checkpoint::{ScrubError, ScrubTargets, TimelineScrubber};
use crate::choice::ChoiceOracle;
use crate::fel::validate_snapshot;
use crate::time::VirtualTime;

impl HybridSimulation {
    /// Moves the run to `target` (Swift `scrub(to:)`): restores the nearest keyframe at or before it (clock,
    /// event list, generator and choice index, model and run position), drops the keyframes after it, and re-runs
    /// the bridge with `handler` up to `target`, which reproduces the original run (Domain Rule 6). Histories are
    /// truncated to the keyframe and re-recorded. The replay advances the clock even while it is paused and never
    /// pauses or resumes it. The observer is rewound to the keyframe first and observes the replay; its stop
    /// request ends the replay early, as a handler's does.
    ///
    /// `max_steps` bounds the replay per call as a run's budget does: `Suspended`, then `scrub` again with the same
    /// target continues it. A scrub never returns `Paused`.
    ///
    /// Everything that can fail on a mismatched keyframe (no keyframe, checksum, no model state, run state, event
    /// list, generator snapshot, missing choice index) and the observer's [`HybridRunObserver::can_rewind`] are
    /// checked before anything changes; then the oracle is moved, the model restored and the observer rewound, each
    /// of which can still fail (the oracle may then have moved; a model that refuses its snapshot leaves the observer
    /// as it was);
    /// the clock and event list change last. An error during the replay does not roll back: the session is gone;
    /// scrub again or start a new run.
    pub fn scrub<E>(
        &mut self,
        target: VirtualTime,
        max_steps: Option<u64>,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridRunStatus, HybridError<E>> {
        let target_micros = micros_of::<E>(target).unwrap_or(-1);
        if let Some(active) = self.active.as_ref() {
            if active.run.replaying && active.request.until == target {
                let result = self.drive(max_steps, oracle, handler, observer);
                self.scrub_trace_ret(HybridScrubTraceCall::Scrub, target, &result, Some(oracle));
                return result;
            }
            self.scrub_trace_call(HybridScrubTraceCall::Scrub, target_micros);
            let refused = Err(HybridError::AlreadyRunning);
            self.scrub_trace_ret(HybridScrubTraceCall::Scrub, target, &refused, None);
            return refused;
        }
        self.scrub_trace_call(HybridScrubTraceCall::Scrub, target_micros);
        let result = self.restore_and_replay(target, max_steps, oracle, handler, observer);
        self.scrub_trace_ret(HybridScrubTraceCall::Scrub, target, &result, Some(oracle));
        result
    }

    fn restore_and_replay<E>(
        &mut self,
        target: VirtualTime,
        max_steps: Option<u64>,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        mut observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridRunStatus, HybridError<E>> {
        micros_of::<E>(target)?;
        let keyframe: HybridKeyframe = self
            .store
            .nearest_keyframe(target)
            .cloned()
            .ok_or(ScrubError::NoPrecedingKeyframe { target })?;
        let kf_micros = micros_of(keyframe.virtual_time)?;
        if let Some(sink) = self.scrub_trace.as_mut() {
            sink.push(HybridScrubTraceRecord::Restore {
                caller: self.trace_caller.clone(),
                t: kf_micros,
            });
        }
        let (state, session) = Self::check_keyframe(&keyframe, kf_micros, &*oracle)?;
        if let Some(observer) = observer.as_deref() {
            observer
                .can_rewind(keyframe.virtual_time)
                .map_err(HybridError::Observer)?;
        }
        // Changes start here.
        if let Some(snapshot) = keyframe.rng.as_ref() {
            let generator = snapshot
                .generator()
                .map_err(|_| ScrubError::InvalidGeneratorSnapshot { id: keyframe.id })?;
            *oracle.generator() = generator;
        }
        if oracle.choice_index().is_some() {
            let index = keyframe
                .choice_index
                .ok_or(ScrubError::KeyframeWithoutChoiceIndex { id: keyframe.id })?;
            oracle.reposition(usize::try_from(index).unwrap_or(usize::MAX))?;
        }
        // The model first (it refuses a snapshot that does not fit, changing nothing), then the observer, so a
        // refused model never leaves a rewound observer.
        self.simulation.restore(&state.simulation)?;
        if let Some(observer) = observer.as_deref_mut() {
            observer
                .rewound(keyframe.virtual_time)
                .map_err(HybridError::Observer)?;
        }
        self.restore_kernel(&keyframe)?;
        self.session = Some(session);
        let grid = state.run.sample_interval_micros;
        let request = HybridRunRequest {
            until: target,
            sample_interval: VirtualTime::from_micros(u64::try_from(grid).unwrap_or_default())?,
            solver: state.run.solver(),
            keyframe_interval: None,
            max_steps,
        };
        self.begin(request, true)?;
        self.drive(max_steps, oracle, handler, observer)
    }

    /// The checks that change nothing: checksum, model state, run state, event list, choice index.
    fn check_keyframe<E>(
        keyframe: &HybridKeyframe,
        kf_micros: i64,
        oracle: &dyn ChoiceOracle,
    ) -> Result<(HybridKeyframeState, Session), HybridError<E>> {
        if !keyframe.is_valid_checksum() {
            return Err(ScrubError::CorruptedKeyframe {
                id: keyframe.id,
                expected: keyframe.checksum,
            }
            .into());
        }
        let state = keyframe
            .hybrid
            .clone()
            .ok_or(HybridError::KeyframeWithoutModelState { id: keyframe.id })?;
        let session = Session::resuming(&state.run, kf_micros)?;
        validate_snapshot(&keyframe.fel).map_err(|e| ScrubError::InvalidSnapshot(e.to_string()))?;
        if let Some(snapshot) = keyframe.rng.as_ref() {
            snapshot
                .generator()
                .map_err(|_| ScrubError::InvalidGeneratorSnapshot { id: keyframe.id })?;
        }
        if oracle.choice_index().is_some() && keyframe.choice_index.is_none() {
            return Err(ScrubError::KeyframeWithoutChoiceIndex { id: keyframe.id }.into());
        }
        Ok((state, session))
    }

    /// Restores the clock and the event list through a [`TimelineScrubber`] holding the bridge's store, and drops
    /// the keyframes after `keyframe`.
    fn restore_kernel<E>(&mut self, keyframe: &HybridKeyframe) -> Result<(), HybridError<E>> {
        let mut scrubber = TimelineScrubber::with_store(std::mem::take(&mut self.store));
        let mut targets = ScrubTargets::new(&mut self.clock, &mut self.fel);
        let restored = scrubber.restore(keyframe, &mut targets);
        if restored.is_ok() {
            scrubber.store_mut().discard(keyframe.virtual_time);
        }
        self.store = std::mem::take(scrubber.store_mut());
        restored?;
        Ok(())
    }
}
