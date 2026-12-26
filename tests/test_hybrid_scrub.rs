// Copyright (c) 2026 the Sarita project authors

//! The Swift hybrid scrub tests (`HybridScrubTests`) with Swift's expected values.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `scrubReproducesRun` | `scrubbing_back_truncates_and_scrubbing_forward_reproduces_the_run` |
//! | `splitRunMatchesSingleRun` | `a_run_split_in_two_continues_as_one_run` |
//! | `keyframeSizeIsConstant` | `keyframes_hold_history_lengths_so_their_size_is_constant` (Swift's 64-byte bound holds after the first keyframe; including it the measured spread is 66 bytes, see the test) |
//! | `scrubKeepsPause` | `a_scrub_keeps_the_pause_and_replays_while_paused` |
//! | `scrubWithoutUsableKeyframeThrows` | `a_scrub_needs_a_hybrid_keyframe_at_or_before_the_target` |

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::{HybridError, HybridRunSummary, HybridSimulation, NoHandler};
use sarita_sim::{KeyframeParts, ScrubError, SimulationKeyframe, VirtualTime, Xoshiro256StarStar};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

struct Ball {
    hybrid: HybridSimulation,
    id: SystemId,
    handler: BallHandler,
    oracle: Xoshiro256StarStar,
}

impl Ball {
    fn new(seed: u64) -> Self {
        let (hybrid, id) = stochastic_ball();
        Self {
            hybrid,
            id,
            handler: BallHandler {
                ball: id,
                choice: false,
            },
            oracle: Xoshiro256StarStar::new(seed),
        }
    }

    fn run(&mut self, until: VirtualTime) -> Result<HybridRunSummary> {
        let status = self.hybrid.run(
            &ball_request(until),
            &mut self.oracle,
            &mut self.handler,
            None,
        )?;
        Ok(*status.finished().expect("finished"))
    }

    fn scrub(&mut self, target: VirtualTime) -> Result<HybridRunSummary> {
        let status = self
            .hybrid
            .scrub(target, None, &mut self.oracle, &mut self.handler, None)?;
        Ok(*status.finished().expect("finished"))
    }

    fn trace(&self) -> [Vec<f64>; 3] {
        let sim = self.hybrid.simulation();
        [
            times(sim, self.id),
            series(sim, self.id, "h"),
            series(sim, self.id, "v"),
        ]
    }

    fn next_draw(&self) -> u64 {
        self.oracle.clone().next_u64()
    }

    fn pending(&self) -> Vec<VirtualTime> {
        self.hybrid.fel().iter().map(|e| e.time).collect()
    }
}

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn scrubbing_back_truncates_and_scrubbing_forward_reproduces_the_run() -> Result<()> {
    let mut model = Ball::new(7);
    let summary = model.run(secs(6))?;
    assert_eq!(summary.keyframes, 13);
    assert!(summary.state_events > 3);
    let original = model.trace();
    let (next_draw, pending) = (model.next_draw(), model.pending());

    model.scrub(ms(2_250))?;
    assert_eq!(model.hybrid.clock().now(), ms(2_250));
    let back = model.trace();
    assert_eq!(back[0], original[0][..226]);
    assert_eq!(bits(&back[1]), bits(&original[1][..226]));
    assert_eq!(
        state(model.hybrid.simulation(), model.id, "h").to_bits(),
        original[1][225].to_bits()
    );
    assert_eq!(model.hybrid.store().len(), 5);

    model.scrub(secs(6))?;
    let again = model.trace();
    assert_eq!(again[0], original[0]);
    assert_eq!(bits(&again[1]), bits(&original[1]));
    assert_eq!(bits(&again[2]), bits(&original[2]));
    assert_eq!(model.next_draw(), next_draw);
    assert_eq!(model.pending(), pending);
    assert_eq!(model.hybrid.store().len(), 13);
    Ok(())
}

#[test]
fn a_run_split_in_two_continues_as_one_run() -> Result<()> {
    let mut whole = Ball::new(11);
    whole.run(secs(4))?;
    let mut split = Ball::new(11);
    split.run(ms(1_730))?;
    split.run(secs(4))?;
    assert_eq!(split.trace()[0], whole.trace()[0]);
    assert_eq!(bits(&split.trace()[1]), bits(&whole.trace()[1]));
    Ok(())
}

#[test]
fn keyframes_hold_history_lengths_so_their_size_is_constant() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.simulation_mut().model_mut().store(ramp, "x")?;
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    let req = sarita_sim::hybrid::HybridRunRequest::new(secs(10), ms(1)).with_keyframes(secs(1));
    hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    let keyframes: Vec<_> = hybrid.store().all().collect();
    assert_eq!(keyframes.len(), 11);
    let sizes: Vec<usize> = keyframes
        .iter()
        .map(|k| serde_json::to_vec(k).expect("json").len())
        .collect();
    let (max, min) = (
        sizes.iter().max().copied().unwrap_or(0),
        sizes.iter().min().copied().unwrap_or(0),
    );
    // Swift's bound: max − min < 64 bytes of its JSON. Measured here: 1138 bytes at t = 0, then 1198 to 1204,
    // a spread of 66: doubles are bit patterns (`0` at t = 0, 19-20 digits later), so the first keyframe is about 60
    // bytes shorter than the rest, against about 200 kB for 10 001 samples if histories were stored. Swift's 64-byte
    // bound holds for every keyframe after the first; the whole spread stays under 128.
    let later = &sizes[1..];
    let spread = |s: &[usize]| s.iter().max().unwrap_or(&0) - s.iter().min().unwrap_or(&0);
    assert!(spread(later) < 64, "Swift's bound after t = 0: {sizes:?}");
    assert!(max - min < 128, "sizes {sizes:?}");
    assert!(
        later.iter().all(|&s| s.abs_diff(later[0]) < 16),
        "no growth: {sizes:?}"
    );
    let last = keyframes
        .last()
        .and_then(|k| k.hybrid.as_ref())
        .expect("hybrid state");
    assert_eq!(last.simulation.systems["ramp"].store.history_length, 10_001);
    assert!(keyframes.iter().all(|k| k.is_valid_checksum()));
    Ok(())
}

#[test]
fn a_scrub_keeps_the_pause_and_replays_while_paused() -> Result<()> {
    let mut model = Ball::new(3);
    model.run(secs(3))?;
    model.hybrid.clock_mut().pause();
    model.scrub(ms(1_200))?;
    assert_eq!(model.hybrid.clock().now(), ms(1_200));
    assert!(model.hybrid.clock().is_paused());
    Ok(())
}

#[test]
fn a_scrub_needs_a_hybrid_keyframe_at_or_before_the_target() -> Result<()> {
    let mut model = Ball::new(5);
    let r = model.scrub(secs(1));
    assert_eq!(
        r,
        Err(HybridError::Scrub(ScrubError::NoPrecedingKeyframe {
            target: secs(1)
        }))
    );
    let id = model.hybrid.store_mut().issue_id();
    let (clock, fel) = (
        model.hybrid.clock().snapshot(),
        model.hybrid.fel().snapshot(),
    );
    let devs_only =
        SimulationKeyframe::create(KeyframeParts::new(id, VirtualTime::ZERO, 1, clock, fel))
            .expect("keyframe");
    model
        .hybrid
        .store_mut()
        .record(devs_only)
        .expect("recorded");
    let r = model.scrub(secs(1));
    assert_eq!(r, Err(HybridError::KeyframeWithoutModelState { id }));
    Ok(())
}
