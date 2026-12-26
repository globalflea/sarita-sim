// Copyright (c) 2026 the Sarita project authors

//! The Swift scrub guard tests (`HybridScrubGuardTests`, the three findings of `HybridScrub.tla`) and the
//! scrub half of `HybridGuardTests.scrubDuringRunThrowsAlreadyRunning`, on slices: where Swift acts while a scrub
//! is suspended at an `await`, the Rust test acts between two slices of the scrub's replay.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `pauseDuringScrubIsKept` | `a_pause_during_a_scrub_is_kept` |
//! | `clockMovedBeforeReplayThrows` | `a_clock_moved_before_the_replay_is_a_clock_desync` |
//! | `captureDuringScrubThrows` | `a_capture_during_a_scrub_is_refused_and_stores_nothing` |
//! | `scrubDuringCaptureThrows` | `a_capture_is_one_call_so_no_scrub_can_interleave` (the state cannot arise) |
//! | `HybridGuardTests.scrubDuringRunThrowsAlreadyRunning` | `a_scrub_during_a_suspended_run_is_refused` |
//! | — | `a_keyframe_with_a_zero_interval_is_a_typed_error_not_a_trap` |

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunStatus, HybridRunSummary, HybridSimulation, NoHandler,
};
use sarita_sim::{SimEvent, VirtualTime};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// A ramp driven by a 1 ms tick (Swift `HybridScrubGuardTests.Host`), run to 5 s with keyframes every 2.5 s.
fn tick_host() -> Result<HybridSimulation> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    hybrid
        .fel_mut()
        .schedule(ms(1), 0, SimEvent::tagged("TICK"));
    let req = HybridRunRequest::new(secs(5), ms(10)).with_keyframes(ms(2_500));
    hybrid.run(&req, &mut generator(), &mut ticker(), None)?;
    Ok(hybrid)
}

fn ticker() -> impl sarita_sim::hybrid::HybridHandler<DynError> {
    on_event(|_: &Event, ctx| {
        ctx.schedule_tag(ms(1), "TICK");
        Ok(())
    })
}

/// Starts a scrub to `target` in slices of 100 steps and returns after the first slice (suspended mid-replay).
fn start_scrub(hybrid: &mut HybridSimulation, target: VirtualTime) -> Result<()> {
    let status = hybrid.scrub(target, Some(100), &mut generator(), &mut ticker(), None)?;
    assert!(
        matches!(status, HybridRunStatus::Suspended { .. }),
        "{status:?}"
    );
    assert!(hybrid.is_running());
    Ok(())
}

fn finish_scrub(hybrid: &mut HybridSimulation, target: VirtualTime) -> Result<HybridRunSummary> {
    loop {
        if let HybridRunStatus::Finished(s) =
            hybrid.scrub(target, Some(100), &mut generator(), &mut ticker(), None)?
        {
            return Ok(s);
        }
    }
}

#[test]
fn a_pause_during_a_scrub_is_kept() -> Result<()> {
    let mut hybrid = tick_host()?;
    start_scrub(&mut hybrid, ms(4_900))?;
    hybrid.clock_mut().pause();
    assert!(hybrid.is_running(), "paused midway");
    let summary = finish_scrub(&mut hybrid, ms(4_900))?;
    assert_eq!(summary.reached, ms(4_900));
    assert_eq!(
        summary.dispatched_events, 2_400,
        "ticks at 2 501 … 4 900 ms"
    );
    assert_eq!(hybrid.clock().now(), ms(4_900));
    assert!(hybrid.clock().is_paused());
    Ok(())
}

#[test]
fn a_clock_moved_before_the_replay_is_a_clock_desync() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    let req = HybridRunRequest::new(secs(1), ms(100)).with_keyframes(ms(500));
    hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    // A scrub to 900 ms with no budget restores the keyframe at 500 ms and stops before its first step.
    let status =
        hybrid.scrub::<DynError>(ms(900), Some(0), &mut generator(), &mut NoHandler, None)?;
    assert_eq!(status, HybridRunStatus::Suspended { at: ms(500) });
    hybrid.clock_mut().seek(ms(800));
    let r = hybrid.scrub::<DynError>(ms(900), None, &mut generator(), &mut NoHandler, None);
    assert_eq!(
        r,
        Err(HybridError::ClockDesync {
            expected: ms(500),
            actual: ms(800)
        })
    );
    assert!(
        !hybrid.is_running(),
        "never resumed from the half-updated state"
    );
    assert_eq!(hybrid.clock().now(), ms(800));
    Ok(())
}

#[test]
fn a_capture_during_a_scrub_is_refused_and_stores_nothing() -> Result<()> {
    let mut hybrid = tick_host()?;
    assert_eq!(hybrid.store().len(), 3, "0, 2.5 s, 5 s");
    start_scrub(&mut hybrid, ms(4_900))?;
    let r = hybrid.capture_keyframe::<DynError>(&mut generator(), None);
    assert!(matches!(r, Err(HybridError::AlreadyRunning)));
    let other = hybrid.scrub(ms(100), None, &mut generator(), &mut ticker(), None);
    assert_eq!(
        other,
        Err(HybridError::AlreadyRunning),
        "a scrub to another target too"
    );
    let run = hybrid.run(
        &HybridRunRequest::new(secs(5), ms(10)),
        &mut generator(),
        &mut ticker(),
        None,
    );
    assert_eq!(run, Err(HybridError::AlreadyRunning), "and a run");
    let summary = finish_scrub(&mut hybrid, ms(4_900))?;
    assert_eq!(summary.reached, ms(4_900));
    assert_eq!(hybrid.store().len(), 2, "5 s discarded, nothing added");
    Ok(())
}

#[test]
fn a_capture_is_one_call_so_no_scrub_can_interleave() -> Result<()> {
    let mut hybrid = tick_host()?;
    hybrid.capture_keyframe::<DynError>(&mut generator(), None)?;
    assert_eq!(hybrid.clock().now(), secs(5));
    assert_eq!(
        hybrid.store().len(),
        4,
        "0, 2.5 s, 5 s and the captured one"
    );
    assert!(hybrid.store().all().all(|k| k.is_valid_checksum()));
    Ok(())
}

#[test]
fn a_scrub_during_a_suspended_run_is_refused() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    let req = HybridRunRequest::new(secs(1), ms(100))
        .with_keyframes(ms(500))
        .with_max_steps(1);
    let status = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    assert!(matches!(status, HybridRunStatus::Suspended { .. }));
    let r = hybrid.scrub::<DynError>(
        VirtualTime::ZERO,
        None,
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::AlreadyRunning));
    let summary = loop {
        let status = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
        if let HybridRunStatus::Finished(s) = status {
            break s;
        }
    };
    assert_eq!(summary.reached, secs(1));
    Ok(())
}

/// Swift traps on a keyframe whose run state holds a zero sample or keyframe interval (grid
/// precondition, `% 0`); here the scrub is a typed error and nothing is restored.
#[test]
fn a_keyframe_with_a_zero_interval_is_a_typed_error_not_a_trap() -> Result<()> {
    use sarita_sim::{KeyframeParts, SimulationKeyframe};
    for (sample, keyframe) in [(0, Some(500_000)), (100_000, Some(0))] {
        let (mut hybrid, _) = ramp_bridge(false);
        let req = HybridRunRequest::new(secs(1), ms(100)).with_keyframes(ms(500));
        hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
        let good = hybrid
            .store()
            .keyframe(ms(500))
            .cloned()
            .expect("keyframe at 500 ms");
        let mut state = good.hybrid.clone().expect("hybrid state");
        state.run.sample_interval_micros = sample;
        state.run.keyframe_interval_micros = keyframe;
        let mut parts = KeyframeParts::new(
            hybrid.store_mut().issue_id(),
            ms(600),
            9,
            good.clock,
            good.fel.clone(),
        );
        parts.rng = good.rng;
        parts.choice_index = good.choice_index;
        parts.hybrid = Some(state);
        hybrid
            .store_mut()
            .record(SimulationKeyframe::create(parts).expect("sealed"))
            .expect("recorded");
        let (clock, pending) = (hybrid.clock().now(), hybrid.fel().len());
        let r = hybrid.scrub::<DynError>(ms(700), None, &mut generator(), &mut NoHandler, None);
        assert!(
            matches!(
                r,
                Err(HybridError::Dynamics(DynError::InvalidConfiguration(_)))
            ),
            "{r:?}"
        );
        assert_eq!(
            (hybrid.clock().now(), hybrid.fel().len()),
            (clock, pending),
            "nothing restored"
        );
        assert_eq!(hybrid.store().len(), 4, "nothing discarded");
    }
    Ok(())
}
