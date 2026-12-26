// Copyright (c) 2026 the Sarita project authors

//! Trace validation of the boundary loop: one record per loop step in the record
//! format of `HybridBoundaryLoopTrace.tla` (its header lists the fields). Times are µs relative to the run's grid
//! origin; `-1` means none. Off unless [`HybridSimulation::start_loop_trace`](super::HybridSimulation::start_loop_trace)
//! is called; with it off the bridge builds no records.

/// An error the trace spec models (`fail` records).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HybridLoopTraceFailure {
    /// `eventInPast`.
    EventInPast,
    /// `zenoLimit`.
    ZenoLimit,
}

impl HybridLoopTraceFailure {
    /// The spec's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::EventInPast => "eventInPast",
            Self::ZenoLimit => "zenoLimit",
        }
    }
}

/// One step of the boundary loop (Swift `HybridLoopTraceRecord`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HybridLoopTraceRecord {
    /// A fresh run starts: its end (after the cap), sample interval, same-instant limit, the pending events' times
    /// (sorted) and the next discrete update.
    Init {
        /// The capped end.
        end: i64,
        /// The sample interval.
        grid: i64,
        /// The same-instant limit.
        zeno: usize,
        /// The pending events' times.
        events: Vec<i64>,
        /// The next discrete update (−1: none).
        disc: i64,
    },
    /// A run with the same end continues a stopped run.
    Resume,
    /// An event at `t` was handled: the events its handler scheduled, in order, and whether this step stopped the
    /// run (handler or observer).
    Dispatch {
        /// The event's time.
        t: i64,
        /// The times of the events the handler scheduled.
        sched: Vec<i64>,
        /// Whether the run is stopped after this step.
        stop: bool,
    },
    /// The discrete systems due now ran: the next update afterwards, the events scheduled, the stop.
    Discrete {
        /// The next discrete update (−1: none).
        disc: i64,
        /// The times of the events the handler scheduled.
        sched: Vec<i64>,
        /// Whether the run is stopped after this step.
        stop: bool,
    },
    /// The boundary sample step: the index taken (−1: none), whether the observer stopped there, whether the
    /// loop ends here.
    Sample {
        /// The sample index taken (−1: none).
        k: i64,
        /// Whether the observer stopped the run at this sample.
        stop: bool,
        /// Whether the loop ends here.
        done: bool,
    },
    /// The planned horizon end; `keyframe` when the next keyframe is earlier than every other bound.
    Plan {
        /// The horizon end.
        next: i64,
        /// Whether the keyframe bound it.
        keyframe: bool,
    },
    /// A horizon was integrated to `stop`, ended by a crossing or an observer stop, observing `samples`.
    Integrate {
        /// Where the horizon ended.
        stop: i64,
        /// Whether a crossing ended it.
        crossing: bool,
        /// Whether an observer stop ended it.
        observer: bool,
        /// The inner samples observed.
        samples: Vec<i64>,
    },
    /// The run failed with an error the spec models.
    Fail(HybridLoopTraceFailure),
    /// The run did something the spec does not model (a scrub's replay, a continuation that is not a resume, a
    /// cancel, another error): the trace must not be checked.
    Unsupported(String),
}

/// The public call a scrub-trace `call` record starts (Swift `HybridScrubTraceCall`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HybridScrubTraceCall {
    /// `run`.
    Run,
    /// `scrub`.
    Scrub,
    /// `capture_keyframe`.
    Capture,
}

impl HybridScrubTraceCall {
    /// The spec's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Scrub => "scrub",
            Self::Capture => "capture",
        }
    }
}

/// What a scrub left behind, for comparison with a fresh run stopped at its target (the trace's `m` and `f`;
/// Swift `HybridScrubReplayState`).
#[derive(Clone, Debug, PartialEq)]
pub struct HybridScrubReplayState {
    /// The model.
    pub model: sarita_sim_dynamics::SimSnapshot,
    /// The oracle's generator.
    pub generator: crate::choice_log::RngSnapshot,
    /// The oracle's choice index.
    pub choice_index: Option<usize>,
    /// The pending events in dispatch order.
    pub pending: Vec<crate::event::Scheduled<crate::event::SimEvent>>,
}

/// One step of the scrub trace, in `HybridScrubTrace.tla`'s record format (Swift `HybridScrubTraceRecord`). Times
/// are µs on the clock (the spec's first run starts at 0).
#[derive(Clone, Debug, PartialEq)]
pub enum HybridScrubTraceRecord {
    /// A public call starts, before its guards. `target`: `run`'s `until`, `scrub`'s target, 0 for a capture.
    Call {
        /// The caller's name.
        caller: String,
        /// The call.
        kind: HybridScrubTraceCall,
        /// Its target (µs).
        target: i64,
    },
    /// `scrub` found the keyframe stamped `t`.
    Restore {
        /// The caller's name.
        caller: String,
        /// The keyframe's time (µs).
        t: i64,
    },
    /// A keyframe stamped `t` with run position `lkf` was stored (by a run, a replay or the public capture).
    Keyframe {
        /// The caller's name.
        caller: String,
        /// The keyframe's time (µs).
        t: i64,
        /// The last keyframe index it holds.
        lkf: i64,
    },
    /// A public call returns: `ok` or the error's spec name; `replay` is the state after a scrub that returned ok.
    Ret {
        /// The caller's name.
        caller: String,
        /// `"ok"`, `"alreadyRunning"`, `"noRun"`, `"noPrecedingKeyframe"`, `"clockDesync"` or `"endBeforeStart"`.
        result: &'static str,
        /// The restored state after a successful scrub.
        replay: Option<Box<HybridScrubReplayState>>,
    },
    /// Something the spec does not model happened: the trace must not be checked.
    Unsupported(String),
}
