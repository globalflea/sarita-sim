// Copyright (c) 2026 the Sarita project authors

//! The ramp host of the two-caller scrub-trace scenarios (Swift `ScrubTraceHost` with `SecondCallerTrigger`): the
//! first caller's calls run in slices (no budget for the first, then one step each) and the second caller acts
//! between two slices, right after the keyframe or the sample that triggers it.

use super::{Line, Recorder, module, module_name};
use crate::hybrid_loop_trace::{parse_line, record_lines};
use crate::hybrid_support::*;
use crate::trace_files::{traces, write_or_compare};
use sarita_sim::Xoshiro256StarStar;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunStatus, HybridRunSummary, HybridSimulation, NoHandler,
};

pub type Error = HybridError<DynError>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug)]
pub enum SecondCall {
    Scrub(i64),
    Capture,
}

/// A ramp on a bridge with the scrub trace on; every run uses the host's sample and keyframe intervals.
pub struct Host {
    pub hybrid: HybridSimulation,
    pub oracle: Xoshiro256StarStar,
    pub rec: Recorder,
    pub sample: i64,
    pub kf: i64,
    pub on_keyframe: Vec<(i64, SecondCall)>,
    pub on_sample: Vec<(i64, SecondCall)>,
    pub second_errors: Vec<Error>,
    pub second_calls: usize,
}

impl Host {
    pub fn new(sample: i64, kf: i64) -> Self {
        let (mut hybrid, ramp) = ramp_bridge(false);
        hybrid
            .simulation_mut()
            .model_mut()
            .store(ramp, "x")
            .expect("store");
        set_input(hybrid.simulation_mut(), ramp, "u", 1.0).expect("u");
        hybrid.start_scrub_trace();
        Self {
            hybrid,
            oracle: generator(),
            rec: Recorder::default(),
            sample,
            kf,
            on_keyframe: Vec::new(),
            on_sample: Vec::new(),
            second_errors: Vec::new(),
            second_calls: 0,
        }
    }

    fn request(&self, until: i64) -> HybridRunRequest {
        HybridRunRequest::new(us(until as u64), us(self.sample as u64))
            .with_keyframes(us(self.kf as u64))
    }

    /// Takes the bridge's records; the keyframe times among them.
    fn take(&mut self) -> Vec<i64> {
        let before = self.rec.lines.len();
        self.rec.add(self.hybrid.take_scrub_trace());
        self.rec.lines[before..]
            .iter()
            .filter(|l| l.op == "keyframe")
            .filter_map(|l| l.t)
            .collect()
    }

    /// One call of the first caller, in slices; the second caller's triggers fire between them.
    fn sliced(&mut self, scrub: Option<i64>, until: i64) -> Result<HybridRunSummary> {
        let mut budget = 0;
        loop {
            let status = match scrub {
                Some(target) => self.hybrid.scrub(
                    us(target as u64),
                    Some(budget),
                    &mut self.oracle,
                    &mut NoHandler,
                    None,
                ),
                None => {
                    let req = self.request(until).with_max_steps(budget);
                    self.hybrid
                        .run(&req, &mut self.oracle, &mut NoHandler, None)
                }
            };
            let keyframes = self.take();
            budget = 1;
            match status? {
                HybridRunStatus::Finished(summary) => return Ok(summary),
                _ => self.fire(&keyframes),
            }
        }
    }

    pub fn run(&mut self, until: i64) -> Result<HybridRunSummary> {
        self.sliced(None, until)
    }

    pub fn scrub(&mut self, target: i64) -> Result<HybridRunSummary> {
        self.sliced(Some(target), 0)
    }

    pub fn capture(&mut self) -> Result<()> {
        let r = self
            .hybrid
            .capture_keyframe::<DynError>(&mut self.oracle, None);
        self.take();
        r.map(|_| ())
    }

    fn fire(&mut self, keyframes: &[i64]) {
        let last = self.hybrid.run_state().map_or(-1, |s| s.last_sample_index);
        let mut due = Vec::new();
        self.on_keyframe.retain(|&(t, call)| {
            !(keyframes.contains(&t) && {
                due.push(call);
                true
            })
        });
        self.on_sample.retain(|&(k, call)| {
            !(last >= k && {
                due.push(call);
                true
            })
        });
        for call in due {
            self.call_as_second(call);
        }
    }

    pub fn call_as_second(&mut self, call: SecondCall) {
        self.second_calls += 1;
        self.hybrid.set_trace_caller("p2");
        let r = match call {
            SecondCall::Scrub(t) => self
                .hybrid
                .scrub(us(t as u64), None, &mut self.oracle, &mut NoHandler, None)
                .map(|_| ()),
            SecondCall::Capture => self
                .hybrid
                .capture_keyframe::<DynError>(&mut self.oracle, None)
                .map(|_| ()),
        };
        self.take();
        self.hybrid.set_trace_caller("p1");
        if let Err(e) = r {
            self.second_errors.push(e);
        }
    }

    /// Resolves `m`/`f` against fresh hosts run to each target; checks every scrub matched; the lines.
    pub fn resolve(&mut self) -> Vec<Line> {
        assert!(
            self.rec.unsupported.is_empty(),
            "{:?}",
            self.rec.unsupported
        );
        let (sample, kf) = (self.sample, self.kf);
        self.rec.resolve(|target| {
            let mut fresh = Host::new(sample, kf);
            fresh.run(target).expect("reference run");
            fresh
                .hybrid
                .trace_state::<DynError>(&mut fresh.oracle)
                .expect("state")
        });
        assert!(!self.rec.replays.is_empty());
        assert!(
            self.rec
                .replays
                .iter()
                .all(|r| r.model_matches && r.fel_matches),
            "a scrub differs from a run"
        );
        self.rec.lines.clone()
    }
}

/// Writes or checks `rs_<name>` and compares it with Swift's `swift` field for field.
pub fn emit_host(name: &str, note: &str, lines: &[Line], swift: &str, end: i64, kf: i64) {
    let full = format!("rs_{name}");
    write_or_compare(
        &format!("{}.tla", module_name(&full)),
        &module(&full, note, end, kf, lines),
    );
    let text = std::fs::read_to_string(traces().join(format!("swift/{}.tla", module_name(swift))))
        .expect("Swift module");
    let theirs: Vec<Vec<(String, String)>> =
        record_lines(&text).iter().map(|l| parse_line(l)).collect();
    let init = Line {
        end: Some(end),
        kf: Some(kf),
        ..Line::op("init")
    };
    let ours: Vec<Vec<(String, String)>> = std::iter::once(&init)
        .chain(lines)
        .map(Line::fields)
        .collect();
    assert_eq!(ours, theirs, "{name} vs Swift {swift}");
}
