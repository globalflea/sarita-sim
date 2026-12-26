// Copyright (c) 2026 the Sarita project authors

//! What the caller lends a run: the handlers (Swift's `eventHandler` and `discreteStepHandler` closures, here one
//! trait passed per call) and the observer (Swift `HybridRunObserver`, borrowed per call). Both use the caller's
//! error type `E`, which the bridge carries in [`HybridError`](super::HybridError).

use super::context::HybridContext;
use crate::event::{Scheduled, SimEvent};
use crate::observation::SimObservation;
use crate::time::VirtualTime;
use sarita_sim_dynamics::Simulation;

/// The model's reactions at boundaries. Every method has a default that does nothing (Swift's handlers are
/// optional), so an implementation overrides only what it needs.
pub trait HybridHandler<E> {
    /// An event of the event list is due now (Swift `eventHandler`). State events (tag
    /// [`STATE_EVENT_TAG`](super::STATE_EVENT_TAG)) go to [`HybridHandler::on_state_event`] instead.
    fn on_event(
        &mut self,
        _event: &Scheduled<SimEvent>,
        _ctx: &mut HybridContext<'_>,
    ) -> Result<(), E> {
        Ok(())
    }

    /// A watcher crossing scheduled as a state event (tag [`STATE_EVENT_TAG`](super::STATE_EVENT_TAG), priority
    /// [`STATE_EVENT_PRIORITY`](super::STATE_EVENT_PRIORITY), description `"<system path>.<variable>"`) is due
    /// now. The default hands it to [`HybridHandler::on_event`], which is what Swift does with every event.
    fn on_state_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), E> {
        self.on_event(event, ctx)
    }

    /// The discrete systems due now have run (Swift `discreteStepHandler`, e.g. to send a controller's output).
    fn on_discrete_step(&mut self, _ctx: &mut HybridContext<'_>) -> Result<(), E> {
        Ok(())
    }
}

/// Handlers that do nothing (a run without events of its own).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoHandler;

impl<E> HybridHandler<E> for NoHandler {}

/// Watches a run: called after each dispatched event, after each discrete step and at each sample, in that
/// superdense order, also during a scrub's replay (Swift `HybridRunObserver`). A scrub first rewinds it to the
/// keyframe it restores. Borrowed per call, never stored by the bridge.
pub trait HybridRunObserver<E> {
    /// Observes the model as it is now. `true` ends the run after this point (at a sample inside a horizon, at
    /// that sample), like `HybridContext::stop`; an error ends the run with [`HybridError::Observer`].
    ///
    /// [`HybridError::Observer`]: super::HybridError::Observer
    fn observe(&mut self, observation: &SimObservation, simulation: &Simulation)
    -> Result<bool, E>;

    /// A keyframe at `time` was recorded, after every observation up to it: keep what a rewind to it needs.
    fn keyframe_captured(&mut self, _time: VirtualTime) {}

    /// Whether a rewind to the keyframe captured at `time` is possible, without changing anything: a scrub asks
    /// before it changes anything and refuses with this error (e.g. a monitor that kept no state for `time`). The
    /// default allows every rewind.
    fn can_rewind(&self, _time: VirtualTime) -> Result<(), E> {
        Ok(())
    }

    /// A scrub restores the keyframe captured at `time` and replays from there: go back to the state kept for it
    /// and forget later ones. Called once the model is restored, after [`HybridRunObserver::can_rewind`] allowed
    /// it; an error here still ends the scrub, with the oracle and model already restored.
    fn rewound(&mut self, _time: VirtualTime) -> Result<(), E> {
        Ok(())
    }
}
