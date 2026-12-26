// Copyright (c) 2026 the Sarita project authors

//! What a [`super::TimelineScrubber`] works on and hands out: the borrowed kernel state ([`ScrubTargets`]), the
//! handler's view of it during a replay ([`ReplayContext`]), the observer trait, the capture options, results and
//! errors.

use super::{CheckpointError, KeyframeId};
use crate::choice::ChoiceError;
use crate::choice_log::RngSnapshot;
use crate::clock::SimulationClock;
use crate::error::SimError;
use crate::fel::FutureEventList;
use crate::queueing::SimulationResource;
use crate::time::VirtualTime;
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::BTreeMap;
use thiserror::Error;

/// The kernel state a scrubber captures and restores, borrowed from its owner (the run loop) for one call.
///
/// The scrubber owns only its keyframes, the ids of the registered resources and its observer; the clock, the event
/// list and the resources stay with the caller, who lends them per call. Resources come as a list of `&mut`
/// references, so they can live anywhere in the caller's model (fields, a `Vec`, a map). Only the resources whose
/// id was registered ([`super::TimelineScrubber::register_resource`]) are captured and restored; others in the list
/// are ignored.
#[derive(Debug)]
pub struct ScrubTargets<'a, T> {
    /// The run's clock.
    pub clock: &'a mut SimulationClock,
    /// The run's pending events.
    pub fel: &'a mut FutureEventList<T>,
    /// The run's resources (registered or not).
    pub resources: Vec<&'a mut SimulationResource>,
}

impl<'a, T> ScrubTargets<'a, T> {
    /// A clock and an event list, no resources.
    pub fn new(clock: &'a mut SimulationClock, fel: &'a mut FutureEventList<T>) -> Self {
        Self {
            clock,
            fel,
            resources: Vec::new(),
        }
    }

    /// Adds a resource to the list.
    #[must_use]
    pub fn with_resource(mut self, resource: &'a mut SimulationResource) -> Self {
        self.resources.push(resource);
        self
    }

    /// The resource with this id, if it is in the list.
    #[must_use]
    pub fn resource(&self, id: &str) -> Option<&SimulationResource> {
        self.resources.iter().find(|r| r.id() == id).map(|r| &**r)
    }

    /// The resource with this id, if it is in the list, mutably.
    pub fn resource_mut(&mut self, id: &str) -> Option<&mut SimulationResource> {
        self.resources
            .iter_mut()
            .find(|r| r.id() == id)
            .map(|r| &mut **r)
    }
}

/// What an event handler gets besides the event: the event list and resources to act on, the clock's pause switch
/// (not its time: only the replay moves time, so no other writer can move the clock under it and Swift's
/// `clockDesync` cannot arise), and the generator.
///
/// `G` is `Option<Xoshiro256StarStar>` (the keyframe's generator) for [`super::TimelineScrubber::scrub`] and the
/// oracle for [`super::TimelineScrubber::scrub_with_oracle`]. A model can drive its original run through the same
/// handler by building a context itself with [`ReplayContext::new`].
#[derive(Debug)]
pub struct ReplayContext<'r, 'a, T, G: ?Sized> {
    targets: &'r mut ScrubTargets<'a, T>,
    generator: &'r mut G,
}

impl<'r, 'a, T, G: ?Sized> ReplayContext<'r, 'a, T, G> {
    /// A context over `targets` and `generator`.
    pub fn new(targets: &'r mut ScrubTargets<'a, T>, generator: &'r mut G) -> Self {
        Self { targets, generator }
    }

    /// The current virtual time.
    #[must_use]
    pub fn now(&self) -> VirtualTime {
        self.targets.clock.now()
    }

    /// Whether the clock is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.targets.clock.is_paused()
    }

    /// Pauses the clock (the user's choice; a replay advances anyway and leaves it paused).
    pub fn pause(&mut self) {
        self.targets.clock.pause();
    }

    /// Resumes the clock.
    pub fn resume(&mut self) {
        self.targets.clock.resume();
    }

    /// The pending events.
    #[must_use]
    pub fn fel(&self) -> &FutureEventList<T> {
        self.targets.fel
    }

    /// The pending events, to schedule or cancel.
    pub fn fel_mut(&mut self) -> &mut FutureEventList<T> {
        self.targets.fel
    }

    /// The resource with this id, if lent.
    #[must_use]
    pub fn resource(&self, id: &str) -> Option<&SimulationResource> {
        self.targets.resource(id)
    }

    /// The resource with this id, if lent, mutably.
    pub fn resource_mut(&mut self, id: &str) -> Option<&mut SimulationResource> {
        self.targets.resource_mut(id)
    }

    /// The generator (or oracle) to draw and decide with.
    pub fn generator(&mut self) -> &mut G {
        self.generator
    }
}

/// Told by a scrubber when it captures and restores keyframes (Swift `TimelineScrubberObserver`), so state kept
/// beside the kernel (a trace monitor) follows the timeline.
pub trait TimelineScrubberObserver {
    /// A keyframe at `time` was recorded: keep what a restore of it needs.
    fn keyframe_captured(&mut self, time: VirtualTime);

    /// The keyframe captured at `time` is about to be restored: go back to the state kept for it. An error ends the
    /// restore before the clock, event list, resources or oracle change ([`ScrubError::Observer`]).
    fn rewound(
        &mut self,
        time: VirtualTime,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

/// The optional parts of a capture (the keyframe's fields other than the kernel state).
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureExtras<H> {
    /// The run's generator.
    pub rng: Option<RngSnapshot>,
    /// How many choices the run's oracle had made.
    pub choice_index: Option<u64>,
    /// Domain state as text.
    pub custom_state: BTreeMap<String, String>,
    /// The hybrid state (for the hybrid bridge).
    pub hybrid: Option<H>,
}

impl<H> Default for CaptureExtras<H> {
    fn default() -> Self {
        Self {
            rng: None,
            choice_index: None,
            custom_state: BTreeMap::new(),
            hybrid: None,
        }
    }
}

/// Where a scrub ended (Swift `ScrubResult`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrubResult {
    /// The time reached (the target, or the clock's cap if lower).
    pub time: VirtualTime,
    /// The keyframe's generator advanced by every draw of the replayed handlers (`None` if the keyframe has none);
    /// for an oracle scrub, the oracle's generator.
    pub rng: Option<Xoshiro256StarStar>,
}

/// Errors of capture, restore and scrub (Swift `ScrubberError` and the keyframe cases of `ChoiceError`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ScrubError {
    /// The keyframe's checksum does not match its fields; nothing was restored.
    #[error("{id} is corrupted (checksum {expected:#010x} does not match)")]
    CorruptedKeyframe {
        /// The keyframe.
        id: KeyframeId,
        /// The checksum it carries.
        expected: u32,
    },
    /// No keyframe at or before the scrub's target.
    #[error("no keyframe at or before {target:?}")]
    NoPrecedingKeyframe {
        /// The scrub's target.
        target: VirtualTime,
    },
    /// The keyframe's generator snapshot is all zeros, a state no generator can reach.
    #[error("{id} holds an all-zero generator state")]
    InvalidGeneratorSnapshot {
        /// The keyframe.
        id: KeyframeId,
    },
    /// An oracle scrub needs a keyframe with a generator.
    #[error("{id} holds no generator")]
    KeyframeWithoutGenerator {
        /// The keyframe.
        id: KeyframeId,
    },
    /// An oracle that counts its choices needs a keyframe with a choice index.
    #[error("{id} holds no choice index")]
    KeyframeWithoutChoiceIndex {
        /// The keyframe.
        id: KeyframeId,
    },
    /// A registered resource is not among the lent resources.
    #[error("registered resource '{0}' was not lent to the scrubber")]
    MissingResource(String),
    /// A part of the keyframe cannot be restored into the lent state (an inconsistent event list or resource
    /// snapshot, or a resource of another id or capacity); nothing was restored.
    #[error("keyframe cannot be restored: {0}")]
    InvalidSnapshot(String),
    /// The keyframe could not be encoded or recorded.
    #[error(transparent)]
    Checkpoint(#[from] CheckpointError),
    /// The replay met an event due before the clock (Swift traps here).
    #[error(transparent)]
    Clock(#[from] SimError),
    /// The oracle failed (reposition, or a tie-break decision during the replay).
    #[error(transparent)]
    Choice(#[from] ChoiceError),
    /// The observer refused the rewind; nothing was restored.
    #[error("observer refused the rewind: {0}")]
    Observer(String),
}

/// Why a scrub stopped: the scrubber's own error or the event handler's.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ReplayError<E> {
    /// The scrubber's error.
    #[error(transparent)]
    Scrub(#[from] ScrubError),
    /// The event handler's error; the scrub stopped right after the handler returned it.
    #[error("event handler failed: {0}")]
    Handler(E),
}
