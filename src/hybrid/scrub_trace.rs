// Copyright (c) 2026 the Sarita project authors

//! Recording of the scrub trace: a `call` record when a public call
//! starts, `ret` when it returns (a suspended slice returns nothing yet; its continuation is the same call), and
//! `unsupported` for what `HybridScrubTrace.tla` does not model. Off unless
//! [`HybridSimulation::start_scrub_trace`] is called.

use super::HybridRunStatus;
use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::trace::{HybridScrubReplayState, HybridScrubTraceCall, HybridScrubTraceRecord};
use crate::checkpoint::ScrubError;
use crate::choice::ChoiceOracle;
use crate::choice_log::RngSnapshot;
use crate::time::VirtualTime;

impl HybridSimulation {
    /// Starts recording scrub-trace records (trace validation; replaces records not taken).
    pub fn start_scrub_trace(&mut self) {
        self.scrub_trace = Some(Vec::new());
    }

    /// The scrub-trace records so far (recording goes on).
    pub fn take_scrub_trace(&mut self) -> Vec<HybridScrubTraceRecord> {
        self.scrub_trace
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// The caller named in scrub-trace records from now on (Swift's task-local `traceCaller`; `"p1"` by default).
    pub fn set_trace_caller(&mut self, caller: &str) {
        caller.clone_into(&mut self.trace_caller);
    }

    /// The state a scrub-trace `ret` compares (model, `oracle`'s generator and choice index, pending events).
    pub fn trace_state<E>(
        &self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<HybridScrubReplayState, HybridError<E>> {
        Ok(HybridScrubReplayState {
            model: self.simulation.snapshot()?,
            generator: RngSnapshot::of(oracle.generator()),
            choice_index: oracle.choice_index(),
            pending: self.fel.iter().cloned().collect(),
        })
    }

    pub(crate) fn scrub_trace_push(&mut self, record: HybridScrubTraceRecord) {
        if let Some(sink) = self.scrub_trace.as_mut() {
            sink.push(record);
        }
    }

    /// A public call starts (Swift `traceCall`'s first lines).
    pub(crate) fn scrub_trace_call(&mut self, kind: HybridScrubTraceCall, target: i64) {
        if self.scrub_trace.is_none() {
            return;
        }
        let caller = self.trace_caller.clone();
        self.scrub_trace_push(HybridScrubTraceRecord::Call {
            caller,
            kind,
            target,
        });
        if self.clock.max_duration().is_some() {
            self.scrub_trace_push(HybridScrubTraceRecord::Unsupported(
                "the clock has a maxDuration".into(),
            ));
        }
    }

    /// A public call returns `result` (nothing while it is only suspended or paused). `oracle` gives a successful
    /// scrub's state.
    pub(crate) fn scrub_trace_ret<E>(
        &mut self,
        kind: HybridScrubTraceCall,
        end: VirtualTime,
        result: &Result<HybridRunStatus, HybridError<E>>,
        oracle: Option<&mut dyn ChoiceOracle>,
    ) {
        if self.scrub_trace.is_none() {
            return;
        }
        let caller = self.trace_caller.clone();
        let record = match result {
            Ok(HybridRunStatus::Finished(summary)) => {
                if summary.stopped_by_handler || summary.stopped_by_observer {
                    self.scrub_trace_push(HybridScrubTraceRecord::Unsupported(
                        "stopped early".into(),
                    ));
                } else if summary.reached < end {
                    let why = format!("reached {:?} before {end:?}", summary.reached);
                    self.scrub_trace_push(HybridScrubTraceRecord::Unsupported(why));
                }
                let replay = match (kind, oracle) {
                    (HybridScrubTraceCall::Scrub, Some(oracle)) => {
                        self.trace_state::<E>(oracle).ok().map(Box::new)
                    }
                    _ => None,
                };
                HybridScrubTraceRecord::Ret {
                    caller,
                    result: "ok",
                    replay,
                }
            }
            Ok(_) => return,
            Err(error) => match Self::scrub_result_name(error) {
                Some(name) => HybridScrubTraceRecord::Ret {
                    caller,
                    result: name,
                    replay: None,
                },
                None => HybridScrubTraceRecord::Unsupported(format!(
                    "{} threw an error the spec does not model",
                    kind.name()
                )),
            },
        };
        self.scrub_trace_push(record);
    }

    /// A capture's `ret`.
    pub(crate) fn scrub_trace_capture<E, T>(&mut self, result: &Result<T, HybridError<E>>) {
        if self.scrub_trace.is_none() {
            return;
        }
        let caller = self.trace_caller.clone();
        let record = match result {
            Ok(_) => HybridScrubTraceRecord::Ret {
                caller,
                result: "ok",
                replay: None,
            },
            Err(error) => match Self::scrub_result_name(error) {
                Some(name) => HybridScrubTraceRecord::Ret {
                    caller,
                    result: name,
                    replay: None,
                },
                None => HybridScrubTraceRecord::Unsupported(
                    "capture threw an error the spec does not model".into(),
                ),
            },
        };
        self.scrub_trace_push(record);
    }

    /// Why a new session is one the spec cannot model (Swift `scrubTraceNewSessionUnsupported`): only the first run
    /// may start one, at 0, with keyframes on.
    pub(crate) fn scrub_trace_new_session(&mut self, start: i64, keyframes: bool) {
        if self.scrub_trace.is_none() {
            return;
        }
        let why = if self.keyframe_sequence > 0 {
            Some("a later run starts a new session".to_string())
        } else if start != 0 {
            Some(format!("the first run starts at {start} µs, not 0"))
        } else if !keyframes {
            Some("the first run has no keyframes".to_string())
        } else {
            None
        };
        if let Some(why) = why {
            self.scrub_trace_push(HybridScrubTraceRecord::Unsupported(why));
        }
    }

    fn scrub_result_name<E>(error: &HybridError<E>) -> Option<&'static str> {
        match error {
            HybridError::AlreadyRunning => Some("alreadyRunning"),
            HybridError::NoRun => Some("noRun"),
            HybridError::ClockDesync { .. } => Some("clockDesync"),
            HybridError::EndBeforeStart { .. } => Some("endBeforeStart"),
            HybridError::Scrub(ScrubError::NoPrecedingKeyframe { .. }) => {
                Some("noPrecedingKeyframe")
            }
            _ => None,
        }
    }
}
