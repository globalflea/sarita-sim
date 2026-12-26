// Copyright (c) 2026 the Sarita project authors

//! The Swift hybrid guard tests (`HybridGuardTests`) with Swift's
//! expected values, and the Rust slice guards (a suspended or paused run, cancel).
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `zeroDelayPingPongHitsZenoLimit` | `zero_delay_ping_pong_hits_the_zeno_limit` |
//! | `zenoLimitIsInclusive` | `the_zeno_limit_is_inclusive` |
//! | `zenoLimitAtDiscreteStepSkipsTheUpdate` | `the_zeno_limit_at_a_discrete_step_skips_the_update` |
//! | `scrubDuringRunThrowsAlreadyRunning` | `a_suspended_run_refuses_other_calls_then_finishes` (the scrub: `test_hybrid_scrub_guards.rs`) |
//! | `externalClockRestoreThrowsClockDesync` | `a_clock_moved_from_outside_is_a_clock_desync` |
//! | — | `cancel_drops_a_suspended_run_and_its_session` |
//! | — | `a_clock_desync_at_a_dispatch_keeps_the_event_pending` |

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunStatus, HybridSimulation, NoHandler,
};
use sarita_sim::{SimEvent, SimulationClock, VirtualTime};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

fn request(until: VirtualTime, interval: VirtualTime) -> HybridRunRequest {
    HybridRunRequest::new(until, interval)
}

fn finish(status: HybridRunStatus) -> sarita_sim::hybrid::HybridRunSummary {
    *status.finished().expect("finished")
}

#[test]
fn zero_delay_ping_pong_hits_the_zeno_limit() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    assert_eq!(hybrid.same_instant_limit, 10_000);
    hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("PING"));
    let mut dispatched = 0;
    let mut handler = on_event(|event: &Event, ctx| {
        dispatched += 1;
        let next = if event.payload.tag == "PING" {
            "PONG"
        } else {
            "PING"
        };
        ctx.schedule_tag(VirtualTime::ZERO, next);
        Ok(())
    });
    let r = hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut handler,
        None,
    );
    assert_eq!(r, Err(HybridError::ZenoLimit { at: ms(500) }));
    assert_eq!(dispatched, 10_000);
    assert_eq!(hybrid.clock().now(), ms(500));
    assert!(!hybrid.is_running());
    Ok(())
}

#[test]
fn the_zeno_limit_is_inclusive() -> Result<()> {
    for (limit, throws) in [(3, false), (2, true)] {
        let (mut hybrid, _) = ramp_bridge(false);
        hybrid.same_instant_limit = limit;
        hybrid.fel_mut().schedule(ms(200), 0, SimEvent::tagged("A"));
        let mut handler = on_event(|event: &Event, ctx| {
            match event.payload.tag.as_str() {
                "A" => _ = ctx.schedule_tag(VirtualTime::ZERO, "B"),
                "B" => _ = ctx.schedule_tag(VirtualTime::ZERO, "C"),
                _ => {}
            }
            Ok(())
        });
        let r = hybrid.run::<DynError>(
            &request(secs(1), ms(100)),
            &mut generator(),
            &mut handler,
            None,
        );
        if throws {
            assert_eq!(r, Err(HybridError::ZenoLimit { at: ms(200) }));
        } else {
            assert_eq!(finish(r?).dispatched_events, 3);
        }
    }
    Ok(())
}

#[test]
fn the_zeno_limit_at_a_discrete_step_skips_the_update() -> Result<()> {
    let mut tick = None;
    let (mut hybrid, _) = ramp_bridge_with(false, SimulationClock::new(), |sim| {
        tick = Some(add_tick(sim, "tick", 200)?);
        Ok(())
    });
    let tick = tick.expect("tick");
    hybrid.same_instant_limit = 1;
    // At 200 µs the event takes the instant's only step; the tick due there is one step too many.
    hybrid.fel_mut().schedule(us(200), 0, SimEvent::tagged("E"));
    let r = hybrid.run::<DynError>(
        &request(us(400), us(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::ZenoLimit { at: us(200) }));
    let updates = hybrid
        .simulation()
        .model()
        .behaviour::<PeriodicTick>(tick)?
        .updates;
    assert_eq!(updates, 1, "only the update at 0");
    Ok(())
}

/// Swift starts the run on a paused clock and yields until it has taken the t = 0 sample; here the run returns
/// `Paused` there.
fn paused_run() -> Result<(HybridSimulation, SystemId)> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.simulation_mut().model_mut().store(ramp, "x")?;
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    hybrid.clock_mut().pause();
    let status = hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    )?;
    assert_eq!(
        status,
        HybridRunStatus::Paused {
            at: VirtualTime::ZERO
        }
    );
    assert_eq!(times(hybrid.simulation(), ramp).len(), 1);
    assert!(hybrid.is_running());
    Ok((hybrid, ramp))
}

#[test]
fn a_suspended_run_refuses_other_calls_then_finishes() -> Result<()> {
    let (mut hybrid, ramp) = paused_run()?;
    let other = request(secs(2), ms(100));
    let r = hybrid.run::<DynError>(&other, &mut generator(), &mut NoHandler, None);
    assert_eq!(r, Err(HybridError::AlreadyRunning));
    let r = hybrid.capture_keyframe::<DynError>(&mut generator(), None);
    assert!(matches!(r, Err(HybridError::AlreadyRunning)));
    hybrid.clock_mut().resume();
    let summary = finish(hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    )?);
    assert_eq!(summary.reached, secs(1));
    assert_eq!(times(hybrid.simulation(), ramp).len(), 11);
    assert!(!hybrid.is_running());
    Ok(())
}

#[test]
fn a_clock_moved_from_outside_is_a_clock_desync() -> Result<()> {
    let (mut hybrid, _) = paused_run()?;
    // The bridge waits to integrate 0 → 1 s; the clock is moved to 2 s and resumed.
    hybrid.clock_mut().seek(secs(2));
    hybrid.clock_mut().resume();
    let r = hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::ClockDesync {
            expected: VirtualTime::ZERO,
            actual: secs(2)
        })
    );
    assert_eq!(hybrid.clock().now(), secs(2));
    assert!(!hybrid.is_running());
    Ok(())
}

#[test]
fn cancel_drops_a_suspended_run_and_its_session() -> Result<()> {
    let (mut hybrid, _) = paused_run()?;
    assert!(hybrid.cancel());
    assert!(!hybrid.is_running() && !hybrid.cancel());
    assert!(matches!(
        hybrid.capture_keyframe::<DynError>(&mut generator(), None),
        Err(HybridError::NoRun)
    ));
    hybrid.clock_mut().resume();
    let summary = finish(hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    )?);
    assert_eq!(summary.reached, secs(1));
    Ok(())
}

/// Swift pops the event before its clock check, so a `clockDesync` at a dispatch loses the event.
#[test]
fn a_clock_desync_at_a_dispatch_keeps_the_event_pending() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    let id = hybrid
        .fel_mut()
        .schedule(VirtualTime::ZERO, 0, SimEvent::tagged("E"));
    hybrid.clock_mut().pause();
    let req = request(secs(1), ms(100));
    let status = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    assert_eq!(
        status,
        HybridRunStatus::Paused {
            at: VirtualTime::ZERO
        }
    );
    assert!(hybrid.fel().contains(id), "waiting before the dispatch");
    hybrid.clock_mut().seek(ms(5));
    hybrid.clock_mut().resume();
    let r = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None);
    assert_eq!(
        r,
        Err(HybridError::ClockDesync {
            expected: VirtualTime::ZERO,
            actual: ms(5)
        })
    );
    assert!(hybrid.fel().contains(id), "the event is still pending");
    Ok(())
}
