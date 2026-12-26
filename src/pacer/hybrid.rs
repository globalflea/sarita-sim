// Copyright (c) 2026 the Sarita project authors

//! The hybrid bridge as a paced simulation (features `pacer` and `hybrid`): one run of
//! [`HybridSimulation::run`] with a fixed request, taken in slices of a small step budget. Slices are invisible
//! to the run (a sliced run is bit for bit the uninterrupted one), so pacing never changes the result.

use super::target::{Advance, AdvanceOutcome, Paced};
use crate::choice::ChoiceOracle;
use crate::hybrid::{
    HybridError, HybridHandler, HybridRunRequest, HybridRunStatus, HybridRunSummary,
    HybridSimulation,
};
use crate::time::VirtualTime;
use std::marker::PhantomData;

/// The default step budget of one slice (handler steps plus integration step attempts).
pub const DEFAULT_PACED_SLICE_STEPS: u64 = 1;

/// One hybrid run driven by the pacer: the bridge, the request (its `until` is the run's end; its `max_steps` is
/// replaced by the slice budget), the oracle and the handlers lent to every slice.
pub struct HybridTarget<O, H, E> {
    bridge: HybridSimulation,
    request: HybridRunRequest,
    oracle: O,
    handler: H,
    /// The step budget of one slice; the pacer overshoots its target by at most one slice.
    pub slice_steps: u64,
    summary: Option<HybridRunSummary>,
    error: PhantomData<fn() -> E>,
}

impl<O, H, E> HybridTarget<O, H, E>
where
    O: ChoiceOracle,
    H: HybridHandler<E>,
{
    /// The run of `request` on `bridge`, with `oracle` and `handler`, in slices of
    /// [`DEFAULT_PACED_SLICE_STEPS`] steps.
    pub fn new(bridge: HybridSimulation, request: HybridRunRequest, oracle: O, handler: H) -> Self {
        Self {
            bridge,
            request,
            oracle,
            handler,
            slice_steps: DEFAULT_PACED_SLICE_STEPS,
            summary: None,
            error: PhantomData,
        }
    }

    /// The bridge.
    pub fn bridge(&self) -> &HybridSimulation {
        &self.bridge
    }

    /// The bridge, mutably (between calls: pause its clock, read the model).
    pub fn bridge_mut(&mut self) -> &mut HybridSimulation {
        &mut self.bridge
    }

    /// The handlers.
    pub fn handler(&self) -> &H {
        &self.handler
    }

    /// The oracle.
    pub fn oracle(&self) -> &O {
        &self.oracle
    }

    /// The run's summary once it finished.
    pub fn summary(&self) -> Option<&HybridRunSummary> {
        self.summary.as_ref()
    }

    /// The bridge, the oracle and the handlers.
    pub fn into_parts(self) -> (HybridSimulation, O, H) {
        (self.bridge, self.oracle, self.handler)
    }

    /// One slice of the run.
    fn slice(&mut self) -> Result<HybridRunStatus, HybridError<E>> {
        let request = self.request.with_max_steps(self.slice_steps.max(1));
        self.bridge
            .run(&request, &mut self.oracle, &mut self.handler, None)
    }
}

impl<O, H, E> Paced for HybridTarget<O, H, E>
where
    O: ChoiceOracle,
    H: HybridHandler<E>,
{
    type Error = HybridError<E>;

    /// The later of the bridge's clock and the model's time (inside a horizon the clock waits at its start while
    /// the model integrates), the model's time rounded to µs.
    fn now(&self) -> VirtualTime {
        let clock = self.bridge.clock().now();
        let model = VirtualTime::from_secs_f64(self.bridge.simulation().time()).unwrap_or(clock);
        clock.max(model)
    }

    /// The earlier of the next event and the next sample interval from now, capped at the run's end; `None` once
    /// the run finished.
    fn next_stop(&self) -> Option<VirtualTime> {
        if self.summary.is_some() {
            return None;
        }
        let sample = self.now().saturating_add(self.request.sample_interval);
        let next = self
            .bridge
            .fel()
            .next_due()
            .map_or(sample, |due| due.min(sample));
        Some(next.min(self.request.until))
    }

    fn advance_to(&mut self, target: VirtualTime, max_units: u64) -> Result<Advance, Self::Error> {
        let mut units = 0;
        loop {
            if self.summary.is_some() {
                return Ok(Advance {
                    units,
                    outcome: AdvanceOutcome::Finished,
                });
            }
            let due_by_target = self.bridge.fel().next_due().is_some_and(|d| d <= target);
            let outcome = if self.now() >= target && !due_by_target {
                AdvanceOutcome::Reached
            } else if units >= max_units {
                AdvanceOutcome::BudgetSpent
            } else {
                units += 1;
                match self.slice()? {
                    HybridRunStatus::Finished(summary) => {
                        self.summary = Some(summary);
                        continue;
                    }
                    HybridRunStatus::Suspended { .. } => continue,
                    HybridRunStatus::Paused { .. } => AdvanceOutcome::Held,
                }
            };
            return Ok(Advance { units, outcome });
        }
    }
}
