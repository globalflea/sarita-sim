// Copyright (c) 2026 the Sarita project authors

//! The boundary-loop trace scenarios of Swift `HybridRecordedTraceTests` on the ramp (stop and resume, zero-delay
//! ping-pong, keyframes, observer stop, event in the past): records equal to Swift's field for field, modules
//! `rs_<name>` in `tests/traces/` (see `test_hybrid_loop_trace.rs` for the list and the regeneration command).

#![cfg(feature = "hybrid")]

mod hybrid_loop_trace;
mod hybrid_support;
mod trace_files;

use hybrid_loop_trace::*;
use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::{HybridError, HybridRunRequest, NoHandler};
use sarita_sim::{SimEvent, VirtualTime};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

#[test]
fn stop_resume() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid
        .fel_mut()
        .schedule(ms(300), 0, SimEvent::tagged("STOP"));
    hybrid
        .fel_mut()
        .schedule(ms(300), 1, SimEvent::tagged("SET"));
    let mut stop_pending = true;
    let mut handler = on_event(|event: &Event, ctx| {
        if event.payload.tag == "STOP" && std::mem::take(&mut stop_pending) {
            ctx.stop();
        }
        if event.payload.tag == "SET" {
            set_input(ctx.simulation_mut(), ramp, "u", 2.0)?;
        }
        Ok(())
    });
    let req = HybridRunRequest::new(secs(1), ms(100)).with_keyframes(ms(300));
    let first = finished(&mut hybrid, &req, &mut handler)?;
    let second = finished(&mut hybrid, &req, &mut handler)?;
    assert!(first.stopped_by_handler && second.reached == secs(1));
    let c = emit(
        "stop_resume",
        "Recorded by test_hybrid_loop_trace: stop mid-instant at 300 ms and resume, keyframes every 300 ms. Expected: accept.",
        &hybrid.take_loop_trace(),
        "rec_stop_resume",
    );
    assert!(c.resumes == 1 && c.keyframe_plans > 0);
    Ok(())
}

#[test]
fn zeno_ping_pong() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid.same_instant_limit = 200;
    hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("PING"));
    let mut handler = on_event(|event: &Event, ctx| {
        ctx.schedule_tag(
            VirtualTime::ZERO,
            if event.payload.tag == "PING" {
                "PONG"
            } else {
                "PING"
            },
        );
        Ok(())
    });
    let r = hybrid.run(
        &HybridRunRequest::new(secs(1), ms(100)),
        &mut generator(),
        &mut handler,
        None,
    );
    assert_eq!(r, Err(HybridError::ZenoLimit { at: ms(500) }));
    let c = emit(
        "zeno_ping_pong",
        "Recorded by test_hybrid_loop_trace: zero-delay ping-pong at 500 ms, sameInstantLimit 200. Expected: accept.",
        &hybrid.take_loop_trace(),
        "rec_zeno_ping_pong",
    );
    assert!(c.dispatches == 200 && c.fails == ["zenoLimit"]);
    Ok(())
}

#[test]
fn keyframes() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("SET"));
    let mut handler = on_event(|event: &Event, ctx| {
        if event.payload.tag == "SET" {
            ctx.schedule_values(VirtualTime::ZERO, 0, "CHAIN", &[2.0]);
        }
        if let (true, Some(v)) = (event.payload.tag == "CHAIN", event.payload.hybrid_values()) {
            set_input(ctx.simulation_mut(), ramp, "u", v[0])?;
        }
        Ok(())
    });
    let req = HybridRunRequest::new(secs(1), ms(100)).with_keyframes(ms(200));
    let summary = finished(&mut hybrid, &req, &mut handler)?;
    assert!(summary.keyframes == 6 && summary.dispatched_events == 2);
    let c = emit(
        "keyframes",
        "Recorded by test_hybrid_loop_trace: superdense chain at 500 ms, keyframes every 200 ms. Expected: accept.",
        &hybrid.take_loop_trace(),
        "rec_keyframes",
    );
    assert!(c.keyframe_plans > 0 && c.dispatches == 2);
    Ok(())
}

#[test]
fn observer_stop() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.start_loop_trace();
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    let mut monitor = RampThresholdStop {
        ramp,
        threshold: 0.45,
        stopped_at: None,
    };
    let req = HybridRunRequest::new(secs(1), ms(100));
    let first = *hybrid
        .run(&req, &mut generator(), &mut NoHandler, Some(&mut monitor))?
        .finished()
        .expect("finished");
    assert!(first.stopped_by_observer && first.reached == ms(500) && monitor.stopped_at == Some(5));
    let second = *hybrid
        .run(&req, &mut generator(), &mut NoHandler, Some(&mut monitor))?
        .finished()
        .expect("finished");
    assert_eq!(second.reached, secs(1));
    let c = emit(
        "observer_stop",
        "Recorded by test_hybrid_loop_trace: threshold observer stops at sample 5 inside a horizon; resumed. Expected: accept.",
        &hybrid.take_loop_trace(),
        "rec_observer_stop",
    );
    assert!(c.observer_stops == 1 && c.resumes == 1);
    Ok(())
}

#[test]
fn event_in_past() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid.clock_mut().advance_to(secs(1))?;
    hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("STALE"));
    let r = hybrid.run::<DynError>(
        &HybridRunRequest::new(secs(2), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert!(matches!(r, Err(HybridError::EventInPast { .. })));
    let c = emit(
        "event_in_past",
        "Recorded by test_hybrid_loop_trace: run from 1 s with an event pending at 500 ms. Expected: accept.",
        &hybrid.take_loop_trace(),
        "rec_event_in_past",
    );
    assert_eq!(c.fails, ["eventInPast"]);
    Ok(())
}
