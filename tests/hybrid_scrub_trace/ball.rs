// Copyright (c) 2026 the Sarita project authors

//! The traced choice ball of the scrub-trace scenarios (Swift `HybridScrubRecordedTraceTests.tracedBall`), and the
//! module helpers shared by the scrub-trace tests.

use super::{Line, Recorder, module, module_name};
use crate::hybrid_loop_trace::{parse_line, record_lines};
use crate::hybrid_support::*;
use crate::trace_files::{traces, write_or_compare};
use sarita_sim::ChoiceOracle;
use sarita_sim::Xoshiro256StarStar;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::trace::HybridScrubReplayState;
use sarita_sim::hybrid::{HybridError, HybridRunSummary, HybridSimulation};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// The choice ball with its scrub trace on.
pub struct Traced<O: ChoiceOracle> {
    pub hybrid: HybridSimulation,
    pub handler: BallHandler,
    pub oracle: O,
    pub rec: Recorder,
}

impl<O: ChoiceOracle> Traced<O> {
    pub fn new(oracle: O) -> Self {
        let (mut hybrid, ball) = stochastic_ball();
        hybrid.start_scrub_trace();
        Self {
            hybrid,
            handler: BallHandler { ball, choice: true },
            oracle,
            rec: Recorder::default(),
        }
    }

    pub fn run(&mut self, until: i64) -> Result<HybridRunSummary> {
        let req = ball_request(us(until as u64));
        let r = self
            .hybrid
            .run(&req, &mut self.oracle, &mut self.handler, None);
        self.rec.add(self.hybrid.take_scrub_trace());
        Ok(*r?.finished().expect("finished"))
    }

    /// A scrub in slices of `budget` steps (`None`: one call).
    pub fn scrub_sliced(&mut self, target: i64, budget: Option<u64>) -> Result<HybridRunSummary> {
        loop {
            let r = self.hybrid.scrub(
                us(target as u64),
                budget,
                &mut self.oracle,
                &mut self.handler,
                None,
            );
            self.rec.add(self.hybrid.take_scrub_trace());
            if let Some(summary) = r?.finished() {
                return Ok(*summary);
            }
        }
    }

    pub fn scrub(&mut self, target: i64) -> Result<HybridRunSummary> {
        self.scrub_sliced(target, None)
    }
}

/// The state of a fresh choice ball run to `target` with `oracle`.
pub fn reference<O: ChoiceOracle>(oracle: O, target: i64) -> HybridScrubReplayState {
    let mut fresh = Traced::new(oracle);
    fresh.run(target).expect("reference run");
    fresh
        .hybrid
        .trace_state::<DynError>(&mut fresh.oracle)
        .expect("state")
}

/// Checks `rec` (supported, every scrub matched), writes or checks `rs_<name>` and compares it with Swift's
/// `swift` module field for field. Returns the lines.
pub fn emit(name: &str, note: &str, rec: &Recorder, swift: &str, end: i64, kf: i64) -> Vec<Line> {
    assert!(rec.unsupported.is_empty(), "{:?}", rec.unsupported);
    assert!(!rec.replays.is_empty());
    for replay in &rec.replays {
        assert!(
            replay.model_matches && replay.fel_matches,
            "scrub to {} µs differs from a run there",
            replay.target
        );
    }
    write_module(name, note, &rec.lines, end, kf);
    compare_with_swift(name, &rec.lines, swift, end, kf);
    rec.lines.clone()
}

pub fn write_module(name: &str, note: &str, lines: &[Line], end: i64, kf: i64) {
    let full = format!("rs_{name}");
    write_or_compare(
        &format!("{}.tla", module_name(&full)),
        &module(&full, note, end, kf, lines),
    );
}

pub fn compare_with_swift(name: &str, lines: &[Line], swift: &str, end: i64, kf: i64) {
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
    assert_eq!(
        ours.len(),
        theirs.len(),
        "{name}: line count vs Swift {swift}"
    );
    for (i, (a, b)) in ours.iter().zip(&theirs).enumerate() {
        assert_eq!(a, b, "{name}: line {} differs from Swift {swift}", i + 1);
    }
}

/// A reference for `Recorder::resolve`: a fresh ball with `Xoshiro256StarStar::new(seed)`.
pub fn seeded(seed: u64) -> impl FnMut(i64) -> HybridScrubReplayState {
    move |target| reference(Xoshiro256StarStar::new(seed), target)
}
