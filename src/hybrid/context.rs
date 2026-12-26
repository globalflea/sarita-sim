// Copyright (c) 2026 the Sarita project authors

//! What a handler sees at a boundary (Swift `HybridContext`): the model, the time, the run's choice oracle, a view
//! of the event list, and deferred scheduling and cancelling, applied by the bridge in order once the handler
//! returns (Swift's `pending`), so the handler never holds the event list mutably.

use crate::choice::{ChoiceError, ChoiceOracle, ChoicePoint};
use crate::event::{EventId, SimEvent};
use crate::fel::FutureEventList;
use crate::time::VirtualTime;
use sarita_sim_dynamics::Simulation;

/// A change to the event list a handler asked for, applied after it returns.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PendingOp {
    /// Schedule `event` `delay` after the boundary.
    Schedule {
        delay: VirtualTime,
        priority: i32,
        event: SimEvent,
    },
    /// Cancel `id`.
    Cancel(EventId),
}

/// The handler's view of a boundary. Borrowed for the length of one handler call.
pub struct HybridContext<'a> {
    simulation: &'a mut Simulation,
    oracle: &'a mut dyn ChoiceOracle,
    fel: &'a FutureEventList<SimEvent>,
    time: VirtualTime,
    pub(crate) pending: Vec<PendingOp>,
    scheduled: u64,
    pub(crate) stop_requested: bool,
}

impl<'a> HybridContext<'a> {
    pub(crate) fn new(
        simulation: &'a mut Simulation,
        oracle: &'a mut dyn ChoiceOracle,
        fel: &'a FutureEventList<SimEvent>,
        time: VirtualTime,
    ) -> Self {
        Self {
            simulation,
            oracle,
            fel,
            time,
            pending: Vec::new(),
            scheduled: 0,
            stop_requested: false,
        }
    }

    /// The boundary time at which the handler runs.
    #[must_use]
    pub fn time(&self) -> VirtualTime {
        self.time
    }

    /// The continuous/discrete model.
    #[must_use]
    pub fn simulation(&self) -> &Simulation {
        self.simulation
    }

    /// The model, mutably: handlers may change its inputs, states and parameters (outputs are propagated after
    /// the handler returns).
    pub fn simulation_mut(&mut self) -> &mut Simulation {
        self.simulation
    }

    /// The run's choice oracle, for draws and for APIs that take one (e.g. `VirtualMesh::route`).
    pub fn oracle(&mut self) -> &mut dyn ChoiceOracle {
        &mut *self.oracle
    }

    /// The events pending now (before this handler's changes are applied).
    #[must_use]
    pub fn fel(&self) -> &FutureEventList<SimEvent> {
        self.fel
    }

    /// A decision of the model's own among `point.arity` outcomes, made by the run's oracle (recorded, replayed
    /// or forced); `natural` is the outcome without steering. Draws nothing.
    pub fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        self.oracle.choose(point, natural)
    }

    /// A Bernoulli decision, `true` with probability `p`, made by the run's oracle; draws one `f64` iff `p > 0`.
    pub fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        self.oracle.choose_bernoulli(point, p)
    }

    /// Schedules `event` `delay` after this boundary (zero delay: delivered at this instant, after the events
    /// already due) and returns the id it will have. A delay that is not a whole µs, or a time that overflows,
    /// fails the run when the bridge applies it.
    ///
    /// Handlers that keep rescheduling each other with zero delay never let time move on; the run ends such a
    /// livelock with `HybridError::ZenoLimit`.
    pub fn schedule(&mut self, delay: VirtualTime, priority: i32, event: SimEvent) -> EventId {
        let id = EventId::from_raw(self.fel.next_id().get().saturating_add(self.scheduled));
        self.scheduled += 1;
        self.pending.push(PendingOp::Schedule {
            delay,
            priority,
            event,
        });
        id
    }

    /// Schedules an event with `tag` and no description, at priority 0, `delay` after this boundary.
    pub fn schedule_tag(&mut self, delay: VirtualTime, tag: &str) -> EventId {
        self.schedule(delay, 0, SimEvent::tagged(tag))
    }

    /// Schedules an event carrying `values` bit-exactly in its description (Swift `schedule(…, values:)`).
    pub fn schedule_values(
        &mut self,
        delay: VirtualTime,
        priority: i32,
        tag: &str,
        values: &[f64],
    ) -> EventId {
        self.schedule(delay, priority, SimEvent::with_values(tag, values))
    }

    /// Cancels the event `id` when the handler returns, in order with this handler's schedules (an id returned by
    /// [`HybridContext::schedule`] can be cancelled). Cancelling an event that is not pending then does nothing.
    pub fn cancel(&mut self, id: EventId) {
        self.pending.push(PendingOp::Cancel(id));
    }

    /// Ends the run after this handler. Events or discrete updates still due at this time run first when the
    /// run is resumed (`run` again), before this time's sample and keyframe, so a stopped-and-resumed run records
    /// what an uninterrupted one does.
    pub fn stop(&mut self) {
        self.stop_requested = true;
    }

    /// Whether a stop was requested.
    #[must_use]
    pub fn stop_requested(&self) -> bool {
        self.stop_requested
    }
}

/// The event a context would schedule, as the trace records it: its time.
pub(crate) fn scheduled_times(time: VirtualTime, pending: &[PendingOp]) -> Vec<VirtualTime> {
    pending
        .iter()
        .filter_map(|op| match op {
            PendingOp::Schedule { delay, .. } => Some(time.saturating_add(*delay)),
            PendingOp::Cancel(_) => None,
        })
        .collect()
}
