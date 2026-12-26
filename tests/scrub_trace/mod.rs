// Copyright (c) 2026 the Sarita project authors

//! Test-only trace recording for `TimelineScrubber`: records a session (the original run, then scrubs, pauses and
//! resumes) in the record format of `TimelineScrubTrace.tla` (its header comment) and writes TLA+ data modules in
//! exactly the format of the hand-made Swift fixtures (`gen_timeline_fixtures.py`).
//!
//! `restore` lines come from the scrubber's observer (`rewound`), `dispatch` lines from the event handler, `ret`
//! lines from the scrub's result; for a scrub that returns, `m` (resources and generator) and `f` (pending events,
//! compared without ids) say whether the scrubbed state equals a fresh run of the original scenario to the target.
//! The caller is always `"p1"`. Times are whole µs (a recorder refuses anything else); the spec's
//! assumptions are checked: no event at time 0, at most one event per µs, no capture after the trace starts.

use crate::scrub_support::{Model, handle, run, run_plain, us};
use sarita_sim::{
    ReplayError, RngSnapshot, ScrubError, SimEvent, TimelineScrubber, TimelineScrubberObserver,
    VirtualTime, Xoshiro256StarStar,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// One trace line (times in µs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Init {
        end: u64,
        events: Vec<u64>,
        kfs: Vec<u64>,
    },
    Call {
        tgt: u64,
    },
    Restore {
        t: u64,
    },
    Dispatch {
        t: u64,
    },
    Ret {
        res: &'static str,
        m: bool,
        f: bool,
    },
    Pause,
    Unpause,
}

/// Something the trace spec cannot express.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    NotWholeMicros(VirtualTime),
    EventAtZero,
    TwoEventsAt(u64),
    CaptureAfterStart(u64),
    Run(String),
}

/// The original run's scenario: what a fresh run is rebuilt from.
#[derive(Debug, Clone)]
pub enum Scenario {
    Ticks(Vec<u64>),
    Arrivals(Vec<u64>),
}

impl Scenario {
    fn model(&self) -> Model {
        match self {
            Self::Ticks(times) => Model::ticks(times),
            Self::Arrivals(times) => Model::arrivals(times),
        }
    }
}

type Shared = Rc<RefCell<(Vec<Record>, Vec<TraceError>)>>;

struct Observer(Shared);

impl TimelineScrubberObserver for Observer {
    fn keyframe_captured(&mut self, time: VirtualTime) {
        self.0
            .borrow_mut()
            .1
            .push(TraceError::CaptureAfterStart(time.as_micros()));
    }

    fn rewound(
        &mut self,
        time: VirtualTime,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut shared = self.0.borrow_mut();
        if !time.is_whole_micros() {
            shared.1.push(TraceError::NotWholeMicros(time));
        }
        shared.0.push(Record::Restore {
            t: time.as_micros(),
        });
        Ok(())
    }
}

/// A recorded session over one original run.
pub struct Session {
    scenario: Scenario,
    seed: u64,
    model: Model,
    scrubber: TimelineScrubber<SimEvent>,
    shared: Shared,
}

fn res_name(error: &ScrubError) -> &'static str {
    match error {
        ScrubError::CorruptedKeyframe { .. } => "corruptedKeyframe",
        ScrubError::NoPrecedingKeyframe { .. } => "noPrecedingKeyframe",
        ScrubError::InvalidGeneratorSnapshot { .. } => "invalidRNGSnapshot",
        ScrubError::KeyframeWithoutGenerator { .. } => "keyframeWithoutGenerator",
        ScrubError::KeyframeWithoutChoiceIndex { .. } => "keyframeWithoutChoiceIndex",
        ScrubError::MissingResource(_) => "missingResource",
        ScrubError::InvalidSnapshot(_) => "invalidSnapshot",
        ScrubError::Checkpoint(_) => "checkpoint",
        ScrubError::Clock(_) => "clock",
        ScrubError::Choice(_) => "choice",
        ScrubError::Observer(_) => "observer",
    }
}

impl Session {
    /// Runs the scenario to `end` (µs) with generator `seed`, capturing keyframes at `kfs` (µs), then starts the
    /// trace with its `init` line.
    pub fn start(scenario: Scenario, seed: u64, end: u64, kfs: &[u64]) -> Result<Self, TraceError> {
        let mut model = scenario.model();
        let mut scrubber = TimelineScrubber::new();
        scrubber.register_resource("cpu");
        let mut rng = Some(Xoshiro256StarStar::new(seed));
        let dispatched = run(&mut model, &mut rng, end, kfs, &mut |targets, rng| {
            if let Err(error) = scrubber.capture_keyframe(targets, rng.as_ref(), BTreeMap::new()) {
                panic!("capture failed: {error}");
            }
        })
        .map_err(TraceError::Run)?;
        let mut seen = BTreeSet::new();
        for &(t, _) in &dispatched {
            if t == 0 {
                return Err(TraceError::EventAtZero);
            }
            if !seen.insert(t) {
                return Err(TraceError::TwoEventsAt(t));
            }
        }
        let mut kf_times = Vec::new();
        for keyframe in scrubber.store().all() {
            if !keyframe.virtual_time.is_whole_micros() {
                return Err(TraceError::NotWholeMicros(keyframe.virtual_time));
            }
            kf_times.push(keyframe.virtual_time.as_micros());
        }
        let init = Record::Init {
            end,
            events: dispatched.iter().map(|(t, _)| *t).collect(),
            kfs: kf_times,
        };
        let shared: Shared = Rc::new(RefCell::new((vec![init], Vec::new())));
        scrubber.set_observer(Some(Box::new(Observer(shared.clone()))));
        Ok(Self {
            scenario,
            seed,
            model,
            scrubber,
            shared,
        })
    }

    pub fn pause(&mut self) {
        self.model.clock.pause();
        self.shared.borrow_mut().0.push(Record::Pause);
    }

    pub fn unpause(&mut self) {
        self.model.clock.resume();
        self.shared.borrow_mut().0.push(Record::Unpause);
    }

    /// `scrub(to: tgt)` with the model's handler; `tgt` in µs.
    pub fn scrub(&mut self, tgt: u64) {
        self.shared.borrow_mut().0.push(Record::Call { tgt });
        let shared = self.shared.clone();
        let result = self
            .scrubber
            .scrub(us(tgt), &mut self.model.targets(), |event, ctx| {
                if !event.time.is_whole_micros() {
                    shared
                        .borrow_mut()
                        .1
                        .push(TraceError::NotWholeMicros(event.time));
                }
                shared.borrow_mut().0.push(Record::Dispatch {
                    t: event.time.as_micros(),
                });
                handle(event, ctx)
            });
        let ret = match result {
            Ok(reached) => {
                let mut fresh = self.scenario.model();
                let mut rng = Some(Xoshiro256StarStar::new(self.seed));
                let fresh_ok = run_plain(&mut fresh, &mut rng, tgt).is_ok();
                let same_rng =
                    reached.rng.as_ref().map(RngSnapshot::of) == rng.as_ref().map(RngSnapshot::of);
                let m = fresh_ok && same_rng && self.model.cpu_state() == fresh.cpu_state();
                let f = fresh_ok && self.model.pending() == fresh.pending();
                Record::Ret { res: "ok", m, f }
            }
            Err(ReplayError::Scrub(error)) => Record::Ret {
                res: res_name(&error),
                m: false,
                f: false,
            },
            Err(ReplayError::Handler(_)) => Record::Ret {
                res: "handlerError",
                m: false,
                f: false,
            },
        };
        self.shared.borrow_mut().0.push(ret);
    }

    /// The scrubber's model, as the session left it.
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The records, or the first thing the spec could not express.
    pub fn finish(self) -> Result<Vec<Record>, TraceError> {
        let (records, errors) = self.shared.borrow().clone();
        match errors.into_iter().next() {
            Some(error) => Err(error),
            None => Ok(records),
        }
    }
}

pub fn module_name(name: &str) -> String {
    format!("TimelineScrubTraceData_{name}")
}

/// The module's text; `note` is its one-line comment.
pub fn module(name: &str, note: &str, records: &[Record]) -> String {
    let body = records.iter().map(line).collect::<Vec<_>>().join(",\n    ");
    format!(
        "---- MODULE {} ----\n\\* {note}\nEXTENDS TimelineScrubTrace\n\nTraceLogValue == <<\n    {body}\n>>\n====\n",
        module_name(name)
    )
}

fn seq(values: &[u64]) -> String {
    let inner: Vec<String> = values.iter().map(u64::to_string).collect();
    format!("<<{}>>", inner.join(", "))
}

fn tla_bool(b: bool) -> &'static str {
    if b { "TRUE" } else { "FALSE" }
}

/// One record, fields in the fixtures' order: op, p, tgt, t, res, m, f, end, events, kfs.
pub fn line(record: &Record) -> String {
    let p = ("p", "\"p1\"".to_owned());
    let fields: Vec<(&str, String)> = match record {
        Record::Init { end, events, kfs } => vec![
            ("op", "\"init\"".into()),
            ("end", end.to_string()),
            ("events", seq(events)),
            ("kfs", seq(kfs)),
        ],
        Record::Call { tgt } => vec![("op", "\"call\"".into()), p, ("tgt", tgt.to_string())],
        Record::Restore { t } => vec![("op", "\"restore\"".into()), p, ("t", t.to_string())],
        Record::Dispatch { t } => vec![("op", "\"dispatch\"".into()), p, ("t", t.to_string())],
        Record::Ret { res, m, f } => vec![
            ("op", "\"ret\"".into()),
            p,
            ("res", format!("\"{res}\"")),
            ("m", tla_bool(*m).into()),
            ("f", tla_bool(*f).into()),
        ],
        Record::Pause => vec![("op", "\"pause\"".into())],
        Record::Unpause => vec![("op", "\"unpause\"".into())],
    };
    let inner: Vec<String> = fields.iter().map(|(k, v)| format!("{k} |-> {v}")).collect();
    format!("[{}]", inner.join(", "))
}

/// The record lines of a module (between `TraceLogValue == <<` and `>>`), without the trailing commas.
pub fn record_lines(module_text: &str) -> Vec<String> {
    module_text
        .lines()
        .skip_while(|l| !l.starts_with("TraceLogValue == <<"))
        .skip(1)
        .take_while(|l| *l != ">>")
        .map(|l| l.trim().trim_end_matches(',').to_owned())
        .collect()
}
