// Copyright (c) 2026 the Sarita project authors

//! Swift `HybridLoopTraceFidelityTests`: Rust runs built to match three of `gen_hybrid_fixtures.py`'s hand-made
//! scenarios record exactly those fixtures (`stop_resume`, `observer_stop`, `zeno`), so the bridge's recording
//! hook writes what the Python model of `advance` does; and a continuation the spec does not model is marked
//! unsupported.

#![cfg(feature = "hybrid")]

mod hybrid_loop_trace;
mod hybrid_support;
mod trace_files;

use hybrid_loop_trace::*;
use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::{HybridError, HybridRunRequest, NoHandler};
use sarita_sim::{SimEvent, SimulationClock, VirtualTime};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, HybridError<DynError>>;

#[test]
fn fixture_stop_resume() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge_with(false, SimulationClock::new(), |sim| {
        add_tick(sim, "extra0", 200).map(|_| ())
    });
    hybrid.start_loop_trace();
    hybrid.same_instant_limit = 100;
    hybrid
        .fel_mut()
        .schedule(us(200), 0, SimEvent::tagged("STOP"));
    let mut handler = on_event(|event: &Event, ctx| {
        if event.time == us(200) {
            ctx.stop();
        }
        Ok(())
    });
    let req = HybridRunRequest::new(us(400), us(100));
    let first = finished(&mut hybrid, &req, &mut handler)?;
    assert!(first.stopped_by_handler && first.reached == us(200));
    assert_eq!(finished(&mut hybrid, &req, &mut handler)?.reached, us(400));
    emit(
        "fixture_stop_resume",
        "A handler stops with a discrete update still due; resumed. Expected: accept.",
        &hybrid.take_loop_trace(),
        "stop_resume",
    );
    Ok(())
}

#[test]
fn fixture_observer_stop() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid.same_instant_limit = 100;
    let mut stopper = SampleStopper {
        stop_at: BTreeSet::from([3]),
    };
    let req = HybridRunRequest::new(us(500), us(100));
    let first = *hybrid
        .run(&req, &mut generator(), &mut NoHandler, Some(&mut stopper))?
        .finished()
        .expect("finished");
    assert!(first.stopped_by_observer && first.reached == us(300));
    let second = *hybrid
        .run(&req, &mut generator(), &mut NoHandler, Some(&mut stopper))?
        .finished()
        .expect("finished");
    assert_eq!(second.reached, us(500));
    emit(
        "fixture_observer_stop",
        "An observer stops at an inner sample; resumed. Expected: accept.",
        &hybrid.take_loop_trace(),
        "observer_stop",
    );
    Ok(())
}

#[test]
fn fixture_zeno() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid.same_instant_limit = 3;
    hybrid
        .fel_mut()
        .schedule(us(100), 0, SimEvent::tagged("PING"));
    let mut handler = on_event(|event: &Event, ctx| {
        ctx.schedule_tag(VirtualTime::ZERO, &event.payload.tag);
        Ok(())
    });
    let r = hybrid.run(
        &HybridRunRequest::new(us(300), us(100)),
        &mut generator(),
        &mut handler,
        None,
    );
    assert_eq!(r, Err(HybridError::ZenoLimit { at: us(100) }));
    emit(
        "fixture_zeno",
        "A handler rescheduling itself at 0 delay hits zenoLimit. Expected: accept (ends aborted).",
        &hybrid.take_loop_trace(),
        "zeno",
    );
    Ok(())
}

#[test]
fn a_continuation_that_is_not_a_resume_is_unsupported() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    let req = |until| HybridRunRequest::new(until, us(100)).with_keyframes(us(100));
    hybrid.run::<DynError>(&req(us(300)), &mut generator(), &mut NoHandler, None)?;
    assert!(unsupported(&hybrid.take_loop_trace()).is_empty());
    hybrid.run::<DynError>(&req(us(500)), &mut generator(), &mut NoHandler, None)?;
    assert_eq!(
        unsupported(&hybrid.take_loop_trace()),
        ["continues a run that was not stopped"]
    );
    // A scrub's replay is not a run the spec models (Swift's last step of this test).
    hybrid.start_loop_trace();
    let status = hybrid.scrub::<DynError>(us(250), None, &mut generator(), &mut NoHandler, None)?;
    assert!(status.finished().is_some_and(|s| s.reached == us(250)));
    assert_eq!(unsupported(&hybrid.take_loop_trace()), ["scrub replay"]);
    // A cancel is not in the spec either.
    let (mut hybrid, _) = ramp_bridge(false);
    hybrid.start_loop_trace();
    hybrid.fel_mut().schedule(us(100), 0, SimEvent::tagged("A"));
    let later = hybrid.fel_mut().schedule(us(200), 0, SimEvent::tagged("B"));
    let mut handler = on_event(|_: &Event, ctx| {
        ctx.cancel(later);
        Ok(())
    });
    hybrid.run(&req(us(300)), &mut generator(), &mut handler, None)?;
    assert_eq!(
        unsupported(&hybrid.take_loop_trace()),
        ["a handler cancelled an event"]
    );
    assert!(hybrid.fel().is_empty());
    Ok(())
}
