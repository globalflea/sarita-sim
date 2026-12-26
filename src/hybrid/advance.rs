// Copyright (c) 2026 the Sarita project authors

//! Swift's `advance(until:)` / `advanceLoop` as a resumable state machine: [`Phase`] is where the loop is, so a
//! slice can return between two steps (a spent budget, a paused clock) and the next call continues there. The
//! order of model calls is Swift's; settle is in `settle.rs`, the horizon and the
//! clock in `horizon.rs` and `clock.rs`.

use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::handler::{HybridHandler, HybridRunObserver};
use super::keyframe::HybridRunState;
use super::session::{Active, Phase, Session};
use super::summary::RunCounters;
use super::trace::{HybridLoopTraceFailure, HybridLoopTraceRecord};
use super::{HybridRunRequest, HybridRunStatus};
use crate::choice::ChoiceOracle;
use crate::error::SimError;
use crate::time::VirtualTime;
use sarita_sim_dynamics::HybridModel;

/// µs of `t`; `NotWholeMicros` unless it is a whole µs.
pub(crate) fn micros_of<E>(t: VirtualTime) -> Result<i64, HybridError<E>> {
    if !t.is_whole_micros() {
        return Err(HybridError::NotWholeMicros(t));
    }
    i64::try_from(t.as_micros()).map_err(|_| HybridError::Time(SimError::TimeOverflow))
}

/// The time of `micros` (non-negative).
pub(crate) fn time_of<E>(micros: i64) -> Result<VirtualTime, HybridError<E>> {
    let micros = u64::try_from(micros).map_err(|_| {
        HybridError::Time(SimError::InvalidTime(format!("{micros} µs is negative")))
    })?;
    Ok(VirtualTime::from_micros(micros)?)
}

/// The step budget of one call (`None`: unlimited).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget(pub(crate) Option<u64>);

impl Budget {
    /// Takes one step; `false` (and nothing taken) when none is left.
    pub(crate) fn take(&mut self) -> bool {
        match &mut self.0 {
            None => true,
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
        }
    }

    /// Whether the budget is spent.
    pub(crate) fn spent(&self) -> bool {
        self.0 == Some(0)
    }
}

/// What one step of the state machine asks the driver to do.
pub(crate) enum Step {
    /// Go on with the next step.
    Continue,
    /// The run is finished.
    Finished,
    /// The budget is spent.
    Suspend,
    /// The clock is paused where the bridge must move it.
    Paused,
}

impl HybridSimulation {
    /// Starts an `advance` of the current session to `request.until` (Swift `advanceLoop`'s first lines): the
    /// session is taken out (a failed run never resumes from a half-updated state), the clock must read where it
    /// stopped, the end is capped at the clock's cap.
    pub(crate) fn begin<E>(
        &mut self,
        request: HybridRunRequest,
        replaying: bool,
    ) -> Result<(), HybridError<E>> {
        let Some(session) = self.session.take() else {
            return Err(HybridError::NoRun);
        };
        let result = self.begin_with(session, request, replaying);
        if let Err(error) = &result {
            self.trace_error(error);
        }
        result
    }

    fn begin_with<E>(
        &mut self,
        s: Session,
        request: HybridRunRequest,
        replaying: bool,
    ) -> Result<(), HybridError<E>> {
        let start = s.reached_micros;
        let expected = time_of(start)?;
        let read = self.clock.now();
        if read != expected {
            return Err(HybridError::ClockDesync {
                expected,
                actual: read,
            });
        }
        let end_time = self
            .clock
            .max_duration()
            .map_or(request.until, |cap| cap.min(request.until));
        if end_time < expected {
            return Err(HybridError::EndBeforeStart {
                start: expected,
                end: end_time,
            });
        }
        let end = micros_of(end_time)?;
        let model = self.simulation.begin_hybrid_run(start, s.grid)?;
        if self.loop_trace.is_some() {
            self.trace_start(&s, end, replaying, &model)?;
        }
        self.active = Some(Box::new(Active {
            request,
            end,
            model,
            run: RunCounters::new(replaying),
            now: start,
            phase: Phase::settle(),
            session: s,
        }));
        Ok(())
    }

    /// Runs the active run until it finishes, the budget is spent or the clock is paused where it must move.
    pub(crate) fn drive<E>(
        &mut self,
        max_steps: Option<u64>,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        mut observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridRunStatus, HybridError<E>> {
        let Some(mut a) = self.active.take() else {
            return Err(HybridError::NoRun);
        };
        let mut budget = Budget(max_steps);
        let result = loop {
            let step = match a.phase {
                Phase::Settle { .. } => self.settle_step(
                    &mut a,
                    &mut budget,
                    oracle,
                    handler,
                    observer.as_deref_mut(),
                ),
                Phase::Boundary => self.boundary_step(&mut a, oracle, observer.as_deref_mut()),
                Phase::Integrate { .. } | Phase::Horizon { .. } | Phase::AdvanceClock { .. } => {
                    self.horizon_step(&mut a, &mut budget, oracle, observer.as_deref_mut())
                }
            };
            match step {
                Ok(Step::Continue) => {}
                Ok(Step::Finished) => break self.finish(*a),
                Ok(Step::Suspend) => break self.keep(a, false),
                Ok(Step::Paused) => break self.keep(a, true),
                Err(error) => break Err(error),
            }
        };
        if let Err(error) = &result {
            self.trace_error(error);
        }
        result
    }

    fn keep<E>(&mut self, a: Box<Active>, paused: bool) -> Result<HybridRunStatus, HybridError<E>> {
        let at = time_of(a.now)?;
        self.active = Some(a);
        Ok(if paused {
            HybridRunStatus::Paused { at }
        } else {
            HybridRunStatus::Suspended { at }
        })
    }

    fn finish<E>(&mut self, a: Active) -> Result<HybridRunStatus, HybridError<E>> {
        let Active {
            end,
            model,
            run,
            now,
            mut session,
            ..
        } = a;
        self.simulation.finish_hybrid_run(&model)?;
        session.reached_micros = now;
        session.stopped_end_micros = (run.stopped && now < end).then_some(end);
        self.session = Some(session);
        Ok(HybridRunStatus::Finished(run.summary(time_of(now)?)))
    }

    /// Records how an `advance` starts: `Init` for a fresh run at its grid origin, `Resume` for a stopped run
    /// continued with the same end, `Unsupported` otherwise (Swift `traceStart`).
    fn trace_start<E>(
        &mut self,
        s: &Session,
        end: i64,
        replaying: bool,
        model: &HybridModel,
    ) -> Result<(), HybridError<E>> {
        let origin = s.grid.origin_micros();
        let record = if replaying {
            HybridLoopTraceRecord::Unsupported("scrub replay".to_string())
        } else if let Some(stopped_end) = s.stopped_end_micros {
            if stopped_end == end {
                HybridLoopTraceRecord::Resume
            } else {
                HybridLoopTraceRecord::Unsupported("resumed with a different end".to_string())
            }
        } else if s.last_sample_index == -1 && s.reached_micros == origin {
            let mut events = Vec::new();
            for t in self.fel.pending_times() {
                events.push(micros_of(t)? - origin);
            }
            let disc = self
                .simulation
                .next_discrete_update_micros(model)?
                .map_or(-1, |d| d - origin);
            HybridLoopTraceRecord::Init {
                end: end - origin,
                grid: s.grid.interval_micros(),
                zeno: self.same_instant_limit,
                events,
                disc,
            }
        } else {
            HybridLoopTraceRecord::Unsupported("continues a run that was not stopped".to_string())
        };
        self.trace(|| record);
        Ok(())
    }

    /// The record for an error out of a run (Swift `traceRecord(for:)`).
    pub(crate) fn trace_error<E>(&mut self, error: &HybridError<E>) {
        let record = match error {
            HybridError::EventInPast { .. } => {
                HybridLoopTraceRecord::Fail(HybridLoopTraceFailure::EventInPast)
            }
            HybridError::ZenoLimit { .. } => {
                HybridLoopTraceRecord::Fail(HybridLoopTraceFailure::ZenoLimit)
            }
            _ => HybridLoopTraceRecord::Unsupported(
                "threw an error the spec does not model".to_string(),
            ),
        };
        self.trace(|| record);
    }

    /// The run state of the current session (for tests and the scrub).
    #[must_use]
    pub fn run_state(&self) -> Option<HybridRunState> {
        self.session
            .as_ref()
            .or(self.active.as_ref().map(|a| &a.session))
            .map(HybridRunState::of)
    }
}
