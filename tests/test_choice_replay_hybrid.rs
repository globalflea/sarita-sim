// Copyright (c) 2026 the Sarita project authors

//! The hybrid half of Swift `ChoiceReplayTests` on Swift's `ChoiceBall` (the stochastic
//! ball deciding each kick's strength through the oracle, `tests/hybrid_support/ball.rs`), with Swift's assertions;
//! mapping in `tests/test_choice_replay.rs`.

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::{HybridError, HybridRunSummary, HybridSimulation};
use sarita_sim::{
    ChoiceKind, ChoiceLog, ChoiceOracle, ChoicePoint, RecordingOracle, ReplayOracle, VirtualTime,
};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// Swift `ChoiceBall`: the bridge, the ball and its handler (kick decision on).
struct ChoiceBall {
    hybrid: HybridSimulation,
    ball: SystemId,
    handler: BallHandler,
}

impl ChoiceBall {
    fn new() -> Self {
        let (hybrid, ball) = stochastic_ball();
        let handler = BallHandler { ball, choice: true };
        Self {
            hybrid,
            ball,
            handler,
        }
    }

    fn run(
        &mut self,
        until: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<HybridRunSummary> {
        let status = self
            .hybrid
            .run(&ball_request(until), oracle, &mut self.handler, None)?;
        Ok(*status.finished().expect("finished"))
    }

    fn scrub(&mut self, target: VirtualTime, oracle: &mut dyn ChoiceOracle) -> Result<()> {
        let status = self
            .hybrid
            .scrub(target, None, oracle, &mut self.handler, None)?;
        assert!(status.finished().is_some_and(|s| s.reached == target));
        Ok(())
    }

    /// Swift `trace`: the stored time, `h` and `v`, as bit patterns.
    fn trace(&self) -> [Vec<u64>; 3] {
        let sim = self.hybrid.simulation();
        let bits = |v: Vec<f64>| v.iter().map(|x| x.to_bits()).collect();
        [
            bits(times(sim, self.ball)),
            bits(series(sim, self.ball, "h")),
            bits(series(sim, self.ball, "v")),
        ]
    }

    fn pending(&self) -> Vec<VirtualTime> {
        self.hybrid.fel().iter().map(|e| e.time).collect()
    }
}

fn next_draw(oracle: &mut dyn ChoiceOracle) -> u64 {
    oracle.generator().clone().next_u64()
}

/// The recorded run of seed 7 to 6 s.
fn recorded() -> Result<(ChoiceBall, RecordingOracle<sarita_sim::Xoshiro256StarStar>)> {
    let mut model = ChoiceBall::new();
    let mut recording = RecordingOracle::seeded(7);
    let summary = model.run(secs(6), &mut recording)?;
    assert!(summary.state_events > 3);
    Ok((model, recording))
}

#[test]
fn hybrid_record_replay() -> Result<()> {
    let (original, mut recording) = recorded()?;
    let log = recording.log().clone();
    let outcomes = log.outcomes();
    assert!(outcomes.contains(&1) && outcomes.contains(&0));
    let kick = ChoicePoint::new(ChoiceKind::Custom, "ball.kick.strong", 2);
    assert!(log.entries.iter().all(|e| e.point == kick));

    let decoded = ChoiceLog::decoded(&log.encoded()?)?;
    let mut replayed = ChoiceBall::new();
    let mut replay = ReplayOracle::new(decoded)?;
    replayed.run(secs(6), &mut replay)?;
    assert_eq!(replayed.trace(), original.trace());
    assert_eq!(next_draw(&mut replay), next_draw(&mut recording));
    assert!(replay.is_complete());
    assert_eq!(replayed.pending(), original.pending());
    Ok(())
}

#[test]
fn hybrid_scrub_re_records() -> Result<()> {
    let (mut model, mut recording) = recorded()?;
    let full = recording.log().clone();
    let trace = model.trace();

    model.scrub(ms(2_250), &mut recording)?;
    let keyframe = model
        .hybrid
        .store()
        .nearest_keyframe(ms(2_250))
        .expect("keyframe");
    let index = usize::try_from(keyframe.choice_index.expect("choice index")).expect("fits");
    assert!(index > 0 && index < full.entries.len());
    assert_eq!(recording.log().entries[..index], full.entries[..index]);

    model.scrub(secs(6), &mut recording)?;
    assert_eq!(recording.log(), &full);
    assert_eq!(model.trace(), trace);
    Ok(())
}

#[test]
fn hybrid_scrub_repositions_replay() -> Result<()> {
    let (original, recording) = recorded()?;
    let mut replayed = ChoiceBall::new();
    let mut replay = ReplayOracle::new(recording.log().clone())?;
    replayed.run(secs(6), &mut replay)?;
    replayed.scrub(ms(3_100), &mut replay)?;
    let keyframe = replayed
        .hybrid
        .store()
        .nearest_keyframe(ms(3_100))
        .expect("keyframe");
    let index = usize::try_from(keyframe.choice_index.expect("choice index")).expect("fits");
    assert!(replay.choice_index().expect("cursor") >= index);
    replayed.scrub(secs(6), &mut replay)?;
    assert!(replay.is_complete());
    assert_eq!(replayed.trace(), original.trace());
    Ok(())
}
