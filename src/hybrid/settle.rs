// Copyright (c) 2026 the Sarita project authors

//! Steps 1 and 2 of a boundary (Swift `settle(atMicros:)`, `finish`, `notify`): events due now, then the discrete
//! updates due now, repeated until neither is left, so zero-delay events emitted at `now` are delivered at `now`.
//! One call does one handler step (or one transition), so a budget can end a slice between two of them.

use super::STATE_EVENT_TAG;
use super::advance::{Budget, Step, micros_of, time_of};
use super::bridge::HybridSimulation;
use super::context::{HybridContext, PendingOp, scheduled_times};
use super::error::HybridError;
use super::handler::{HybridHandler, HybridRunObserver};
use super::session::{Active, Phase};
use super::summary::RunCounters;
use super::trace::HybridLoopTraceRecord;
use crate::choice::ChoiceOracle;
use crate::observation::{SimObservation, SimObservationPoint};
use crate::time::VirtualTime;

impl HybridSimulation {
    /// One step of settle at `a.now`.
    pub(crate) fn settle_step<E>(
        &mut self,
        a: &mut Active,
        budget: &mut Budget,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Step, HybridError<E>> {
        let Phase::Settle { events, progressed } = a.phase else {
            return Ok(Step::Continue);
        };
        if a.run.stopped {
            a.phase = Phase::Boundary;
            return Ok(Step::Continue);
        }
        let now = a.now;
        if events {
            let head = match self.fel.peek() {
                Some(head) => Some(micros_of(head.time)?),
                None => None,
            };
            if head.is_none_or(|t| t > now) {
                a.phase = Phase::Settle {
                    events: false,
                    progressed,
                };
                return Ok(Step::Continue);
            }
            return self.dispatch(a, budget, oracle, handler, observer);
        }
        let mut progressed = progressed;
        if self.discrete_due(now, &a.model)? {
            if !budget.take() {
                return Ok(Step::Suspend);
            }
            self.discrete(a, oracle, handler, observer)?;
            progressed = true;
        }
        a.phase = if progressed && !a.run.stopped {
            Phase::settle()
        } else {
            Phase::Boundary
        };
        Ok(Step::Continue)
    }

    /// Dispatches the head event, due at or before `a.now` (Swift `settle`'s inner loop body).
    fn dispatch<E>(
        &mut self,
        a: &mut Active,
        budget: &mut Budget,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Step, HybridError<E>> {
        let now = a.now;
        let Some(head) = self.fel.peek() else {
            return Ok(Step::Continue);
        };
        if budget.spent() {
            return Ok(Step::Suspend);
        }
        if micros_of(head.time)? != now {
            return Err(HybridError::EventInPast {
                event: Box::new(head.clone()),
                now: time_of(now)?,
            });
        }
        a.run.check_step(now, self.same_instant_limit)?;
        // The clock check (Swift `advanceClock(from: now, to: now)`) comes before the pop: Swift pops first, so a
        // `clockDesync` there loses the event.
        if !self.advance_clock(now, now, a.run.replaying)? {
            return Ok(Step::Paused);
        }
        budget.take();
        a.run.count_step(now);
        let Some(event) = self.fel.pop() else {
            return Ok(Step::Continue);
        };
        let time = event.time;
        let mut ctx = HybridContext::new(&mut self.simulation, &mut *oracle, &self.fel, time);
        let handled = if event.payload.tag == STATE_EVENT_TAG {
            handler.on_state_event(&event, &mut ctx)
        } else {
            handler.on_event(&event, &mut ctx)
        };
        let (pending, stop) = (std::mem::take(&mut ctx.pending), ctx.stop_requested);
        handled.map_err(HybridError::Handler)?;
        self.apply(a, time, pending.as_slice(), stop)?;
        a.run.dispatched_events += 1;
        let point = SimObservationPoint::Event {
            sequence: event.sequence,
        };
        self.notify(observer, point, now, oracle, &mut a.run)?;
        self.trace_step(a, Some(time), time, &pending)?;
        if !a.run.stopped {
            a.phase = Phase::Settle {
                events: true,
                progressed: true,
            };
        }
        Ok(Step::Continue)
    }

    /// Runs the discrete systems due now and the discrete-step handler.
    fn discrete<E>(
        &mut self,
        a: &mut Active,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<(), HybridError<E>> {
        let now = a.now;
        // Counted before the update runs, as an event is before its dispatch (TLC `RunDiscrete`).
        a.run.check_step(now, self.same_instant_limit)?;
        a.run.count_step(now);
        self.simulation
            .run_due_discrete_systems(&a.model, now, a.session.grid)?;
        let time = time_of(now)?;
        let mut ctx = HybridContext::new(&mut self.simulation, &mut *oracle, &self.fel, time);
        let handled = handler.on_discrete_step(&mut ctx);
        let (pending, stop) = (std::mem::take(&mut ctx.pending), ctx.stop_requested);
        handled.map_err(HybridError::Handler)?;
        self.apply(a, time, pending.as_slice(), stop)?;
        self.notify(
            observer,
            SimObservationPoint::Discrete,
            now,
            oracle,
            &mut a.run,
        )?;
        self.trace_step(a, None, time, &pending)
    }

    /// Swift `finish`: the handler's schedules and cancels in order, output propagation, the stop request. Every
    /// time is checked before the first change, so a bad delay leaves the event list as the handler found it.
    fn apply<E>(
        &mut self,
        a: &mut Active,
        time: VirtualTime,
        pending: &[PendingOp],
        stop: bool,
    ) -> Result<(), HybridError<E>> {
        let mut times = Vec::with_capacity(pending.len());
        for op in pending {
            if let PendingOp::Schedule { delay, .. } = op {
                let at = time.checked_add(*delay)?;
                micros_of::<E>(at)?;
                times.push(at);
            }
        }
        let mut times = times.into_iter();
        for op in pending {
            match op {
                PendingOp::Schedule {
                    priority, event, ..
                } => {
                    if let Some(at) = times.next() {
                        self.fel.schedule(at, *priority, event.clone());
                    }
                }
                PendingOp::Cancel(id) => {
                    self.fel.cancel(*id);
                }
            }
        }
        self.simulation
            .propagate_outputs(&a.model, micros_of(time)?, a.session.grid)?;
        if stop {
            a.run.stopped = true;
        }
        Ok(())
    }

    /// Records a settle step: the event dispatched at `event` (or the discrete update, `None`).
    fn trace_step<E>(
        &mut self,
        a: &Active,
        event: Option<VirtualTime>,
        time: VirtualTime,
        pending: &[PendingOp],
    ) -> Result<(), HybridError<E>> {
        if self.loop_trace.is_none() {
            return Ok(());
        }
        let origin = a.session.grid.origin_micros();
        if pending.iter().any(|op| matches!(op, PendingOp::Cancel(_))) {
            self.trace(|| {
                HybridLoopTraceRecord::Unsupported("a handler cancelled an event".to_string())
            });
        }
        let mut sched = Vec::new();
        for t in scheduled_times(time, pending) {
            sched.push(micros_of(t)? - origin);
        }
        let stop = a.run.stopped;
        let record = match event {
            Some(t) => HybridLoopTraceRecord::Dispatch {
                t: micros_of(t)? - origin,
                sched,
                stop,
            },
            None => {
                let disc = self
                    .simulation
                    .next_discrete_update_micros(&a.model)?
                    .map_or(-1, |d| d - origin);
                HybridLoopTraceRecord::Discrete { disc, sched, stop }
            }
        };
        self.trace(|| record);
        Ok(())
    }

    /// Reports `point` at `micros` to the observer; whether it asked to stop.
    pub(crate) fn observe<E>(
        &self,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
        point: SimObservationPoint,
        micros: i64,
        oracle: &dyn ChoiceOracle,
    ) -> Result<bool, HybridError<E>> {
        let Some(observer) = observer else {
            return Ok(false);
        };
        let observation = SimObservation::new(point, time_of(micros)?, oracle.choice_index());
        observer
            .observe(&observation, &self.simulation)
            .map_err(HybridError::Observer)
    }

    /// `observe` at a boundary: a stop request ends the run after this boundary (a run a handler already stopped
    /// is still observed, and counts as stopped by the handler).
    pub(crate) fn notify<E>(
        &self,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
        point: SimObservationPoint,
        micros: i64,
        oracle: &dyn ChoiceOracle,
        run: &mut RunCounters,
    ) -> Result<(), HybridError<E>> {
        if self.observe(observer, point, micros, oracle)? && !run.stopped {
            run.stopped = true;
            run.stopped_by_observer = true;
        }
        Ok(())
    }
}
