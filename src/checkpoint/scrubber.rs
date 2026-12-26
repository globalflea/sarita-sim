// Copyright (c) 2026 the Sarita project authors

//! The timeline scrubber (Swift `TimelineScrubber`): keyframe capture and restore. The scrub itself is in
//! `scrub.rs`.

use super::scrub_types::{CaptureExtras, ScrubError, ScrubTargets, TimelineScrubberObserver};
use super::{CheckpointStore, KeyframeParts, NoHybridState, SimulationKeyframe};
use crate::choice::ChoiceOracle;
use crate::choice_log::RngSnapshot;
use crate::fel::validate_snapshot;
use crate::queueing::SimulationResource;
use sarita_core::algorithms::Xoshiro256StarStar;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Captures keyframes of a run and scrubs its timeline (Swift `TimelineScrubber`, an actor there; a plain owned
/// value here).
///
/// **Borrowing.** The scrubber owns its [`CheckpointStore`], the ids of the registered resources, a sequence counter
/// and an optional observer. The kernel state (clock, event list, resources) and the oracle stay with the run loop,
/// their single owner, and are lent for the length of each call as a [`ScrubTargets`] of `&mut` references (and a
/// `&mut` oracle). Nothing is shared or locked, and a scrub holds `&mut self`, so a second scrub cannot start while
/// one is running (Swift's `alreadyScrubbing` is a compile error here):
///
/// ```compile_fail,E0499
/// use sarita_sim::checkpoint::{ScrubTargets, TimelineScrubber};
/// use sarita_sim::{FutureEventList, SimEvent, SimulationClock, VirtualTime};
///
/// let (mut clock, mut fel) = (SimulationClock::new(), FutureEventList::<SimEvent>::new());
/// let (mut clock2, mut fel2) = (SimulationClock::new(), FutureEventList::<SimEvent>::new());
/// let mut scrubber = TimelineScrubber::<SimEvent>::new();
/// let mut targets = ScrubTargets::new(&mut clock, &mut fel);
/// scrubber.scrub(VirtualTime::ZERO, &mut targets, |_event, _ctx| {
///     // A nested scrub from the handler: `scrubber` is already borrowed mutably by the outer scrub.
///     let mut other = ScrubTargets::new(&mut clock2, &mut fel2);
///     scrubber.scrub(VirtualTime::ZERO, &mut other, |_, _| Ok::<(), ()>(())).map(|_| ()).map_err(|_| ())
/// });
/// ```
///
/// The same code without the nested call compiles:
///
/// ```
/// use sarita_sim::checkpoint::{ScrubTargets, TimelineScrubber};
/// use sarita_sim::{FutureEventList, SimEvent, SimulationClock, VirtualTime};
///
/// let (mut clock, mut fel) = (SimulationClock::new(), FutureEventList::<SimEvent>::new());
/// let mut scrubber = TimelineScrubber::<SimEvent>::new();
/// let mut targets = ScrubTargets::new(&mut clock, &mut fel);
/// scrubber.capture_keyframe(&targets, None, Default::default()).unwrap();
/// let reached = scrubber.scrub(VirtualTime::ZERO, &mut targets, |_event, _ctx| Ok::<(), ()>(())).unwrap();
/// assert_eq!(reached.time, VirtualTime::ZERO);
/// ```
pub struct TimelineScrubber<T, H = NoHybridState> {
    pub(super) store: CheckpointStore<T, H>,
    pub(super) registered: BTreeSet<String>,
    sequence_counter: u64,
    pub(super) observer: Option<Box<dyn TimelineScrubberObserver>>,
}

impl<T, H> fmt::Debug for TimelineScrubber<T, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineScrubber")
            .field("keyframes", &self.store.len())
            .field("registered", &self.registered)
            .field("sequence_counter", &self.sequence_counter)
            .field("observer", &self.observer.is_some())
            .finish()
    }
}

impl<T, H> Default for TimelineScrubber<T, H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, H> TimelineScrubber<T, H> {
    /// A scrubber with an empty store of Swift's default capacity.
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: CheckpointStore::default(),
            registered: BTreeSet::new(),
            sequence_counter: 0,
            observer: None,
        }
    }

    /// A scrubber recording into `store`.
    #[must_use]
    pub fn with_store(store: CheckpointStore<T, H>) -> Self {
        Self {
            store,
            ..Self::new()
        }
    }

    /// The keyframes.
    #[must_use]
    pub fn store(&self) -> &CheckpointStore<T, H> {
        &self.store
    }

    /// The keyframes, mutably (to discard a future after a scrub, or clear).
    pub fn store_mut(&mut self) -> &mut CheckpointStore<T, H> {
        &mut self.store
    }

    /// Registers a resource by id: from now on captures snapshot it and restores restore it.
    pub fn register_resource(&mut self, id: impl Into<String>) {
        self.registered.insert(id.into());
    }

    /// The registered resource ids, in order.
    pub fn registered_resources(&self) -> impl Iterator<Item = &str> {
        self.registered.iter().map(String::as_str)
    }

    /// Sets the observer told about every keyframe captured and restored from now on (`None` removes it).
    pub fn set_observer(&mut self, observer: Option<Box<dyn TimelineScrubberObserver>>) {
        self.observer = observer;
    }

    /// The last sequence number given to a recorded keyframe (0 before the first).
    #[must_use]
    pub fn sequence_counter(&self) -> u64 {
        self.sequence_counter
    }
}

impl<T: Clone + Serialize, H: Clone + Serialize> TimelineScrubber<T, H> {
    /// Captures and records a keyframe of `targets` at the clock's time, with `extras`; tells the observer.
    ///
    /// `MissingResource` if a registered resource is not lent, or a `Checkpoint` error from encoding or recording;
    /// then nothing is recorded and the sequence number is not consumed (an issued id may be).
    pub fn capture(
        &mut self,
        targets: &ScrubTargets<'_, T>,
        extras: CaptureExtras<H>,
    ) -> Result<SimulationKeyframe<T, H>, ScrubError> {
        let time = targets.clock.now();
        let mut resources = BTreeMap::new();
        for id in &self.registered {
            let resource = targets
                .resource(id)
                .ok_or_else(|| ScrubError::MissingResource(id.clone()))?;
            resources.insert(id.clone(), resource.snapshot());
        }
        let sequence = self.sequence_counter.saturating_add(1);
        let mut parts = KeyframeParts::new(
            self.store.issue_id(),
            time,
            sequence,
            targets.clock.snapshot(),
            targets.fel.snapshot(),
        );
        parts.resources = resources;
        parts.rng = extras.rng;
        parts.custom_state = extras.custom_state;
        parts.choice_index = extras.choice_index;
        parts.hybrid = extras.hybrid;
        let keyframe = SimulationKeyframe::create(parts)?;
        self.store.record(keyframe.clone())?;
        self.sequence_counter = sequence;
        if let Some(observer) = self.observer.as_mut() {
            observer.keyframe_captured(time);
        }
        Ok(keyframe)
    }

    /// Captures a keyframe with an optional generator and custom state (Swift `captureKeyframe(rng:customState:)`).
    pub fn capture_keyframe(
        &mut self,
        targets: &ScrubTargets<'_, T>,
        rng: Option<&Xoshiro256StarStar>,
        custom_state: BTreeMap<String, String>,
    ) -> Result<SimulationKeyframe<T, H>, ScrubError> {
        let extras = CaptureExtras {
            rng: rng.map(RngSnapshot::of),
            custom_state,
            ..CaptureExtras::default()
        };
        self.capture(targets, extras)
    }

    /// Captures a keyframe with `oracle`'s generator and its choice index (Swift `captureKeyframe(oracle:)`).
    pub fn capture_keyframe_with_oracle<O: ChoiceOracle>(
        &mut self,
        targets: &ScrubTargets<'_, T>,
        oracle: &mut O,
        custom_state: BTreeMap<String, String>,
    ) -> Result<SimulationKeyframe<T, H>, ScrubError> {
        let extras = CaptureExtras {
            rng: Some(RngSnapshot::of(oracle.generator())),
            choice_index: oracle
                .choice_index()
                .map(|index| u64::try_from(index).unwrap_or(u64::MAX)),
            custom_state,
            hybrid: None,
        };
        self.capture(targets, extras)
    }

    /// Restores `targets` from `keyframe` (Swift `restore(from:)`): the clock's time (its pause state and cap are
    /// kept), the event list and the registered resources; returns the keyframe's generator, if it has one.
    ///
    /// Everything is checked before anything changes: the checksum (`CorruptedKeyframe`), the generator snapshot
    /// (`InvalidGeneratorSnapshot`), the event list and every registered resource's snapshot against the lent
    /// resource (`InvalidSnapshot`, `MissingResource`); then the observer is told and may refuse (`Observer`). On
    /// any error nothing was restored. Registered resources the keyframe does not hold are left as they are.
    pub fn restore(
        &mut self,
        keyframe: &SimulationKeyframe<T, H>,
        targets: &mut ScrubTargets<'_, T>,
    ) -> Result<Option<Xoshiro256StarStar>, ScrubError> {
        let rng = self.check(keyframe, targets)?;
        self.apply(keyframe, targets)?;
        Ok(rng)
    }

    /// The checks of [`TimelineScrubber::restore`]; changes nothing.
    pub(super) fn check(
        &self,
        keyframe: &SimulationKeyframe<T, H>,
        targets: &ScrubTargets<'_, T>,
    ) -> Result<Option<Xoshiro256StarStar>, ScrubError> {
        if !keyframe.is_valid_checksum() {
            return Err(ScrubError::CorruptedKeyframe {
                id: keyframe.id,
                expected: keyframe.checksum,
            });
        }
        let rng = match &keyframe.rng {
            Some(snapshot) => Some(
                snapshot
                    .generator()
                    .map_err(|_| ScrubError::InvalidGeneratorSnapshot { id: keyframe.id })?,
            ),
            None => None,
        };
        validate_snapshot(&keyframe.fel).map_err(|e| ScrubError::InvalidSnapshot(e.to_string()))?;
        for (id, snapshot) in &keyframe.resources {
            if !self.registered.contains(id) {
                continue;
            }
            let lent = targets
                .resource(id)
                .ok_or_else(|| ScrubError::MissingResource(id.clone()))?;
            if lent.capacity() != snapshot.capacity || snapshot.id != *id {
                return Err(ScrubError::InvalidSnapshot(format!(
                    "snapshot of '{}' (capacity {}) for resource '{id}' (capacity {})",
                    snapshot.id,
                    snapshot.capacity,
                    lent.capacity()
                )));
            }
            SimulationResource::from_snapshot(snapshot)
                .map_err(|e| ScrubError::InvalidSnapshot(e.to_string()))?;
        }
        Ok(rng)
    }

    /// Tells the observer, then restores; call after [`TimelineScrubber::check`] passed.
    pub(super) fn apply(
        &mut self,
        keyframe: &SimulationKeyframe<T, H>,
        targets: &mut ScrubTargets<'_, T>,
    ) -> Result<(), ScrubError> {
        if let Some(observer) = self.observer.as_mut() {
            observer
                .rewound(keyframe.virtual_time)
                .map_err(|e| ScrubError::Observer(e.to_string()))?;
        }
        targets.clock.restore(&keyframe.clock);
        // Checked above, so these do not fail; an error would still be returned, not ignored.
        targets
            .fel
            .restore(&keyframe.fel)
            .map_err(|e| ScrubError::InvalidSnapshot(e.to_string()))?;
        for (id, snapshot) in &keyframe.resources {
            if !self.registered.contains(id) {
                continue;
            }
            if let Some(resource) = targets.resource_mut(id) {
                resource
                    .restore(snapshot)
                    .map_err(|e| ScrubError::InvalidSnapshot(e.to_string()))?;
            }
        }
        Ok(())
    }
}
