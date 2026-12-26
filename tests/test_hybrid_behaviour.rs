// Copyright (c) 2026 the Sarita project authors

//! The Swift hybrid-bridge behaviour tests (`HybridBehaviourTests`) with Swift's expected values; the guard
//! tests are in `test_hybrid_guards.rs`.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `superdenseEventsAndSingleSample` | `superdense_events_and_a_single_sample` |
//! | `pauseSuspendsRun` | `a_paused_clock_pauses_the_run_until_it_resumes` |
//! | `stopEndsRun` | `stop_ends_the_run_at_its_boundary` |
//! | `maxDurationCapsRun` | `the_clock_cap_ends_the_run` |
//! | `invalidRunsThrow` | `invalid_runs_are_typed_errors` |
//! | `payloadRoundTrip` | `payload_values_round_trip_bit_exactly` |

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem};
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunStatus, HybridSimulation, NoHandler,
    decode_hybrid_values, encode_hybrid_values,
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
fn superdense_events_and_a_single_sample() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(true);
    hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("SET"));
    let mut seen: Vec<(String, VirtualTime)> = Vec::new();
    let mut handler = on_event(|event: &Event, ctx| {
        seen.push((event.payload.tag.clone(), event.time));
        if event.payload.tag == "SET" {
            ctx.schedule_values(VirtualTime::ZERO, 0, "CHAIN", &[2.0]);
        }
        if event.payload.tag == "CHAIN"
            && let Some(u) = event
                .payload
                .hybrid_values()
                .and_then(|v| v.first().copied())
        {
            set_input(ctx.simulation_mut(), ramp, "u", u)?;
        }
        Ok(())
    });
    hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut handler,
        None,
    )?;

    let tags: Vec<&str> = seen.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(tags, ["SET", "CHAIN"]);
    assert!(seen.iter().all(|(_, t)| *t == ms(500)));
    let sim = hybrid.simulation();
    let expected: Vec<f64> = (0..=10).map(|k| f64::from(k) * 0.1).collect();
    assert_eq!(times(sim, ramp), expected);
    assert_eq!(
        series(sim, ramp, "u"),
        [0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0]
    );
    assert!(
        (state(sim, ramp, "x") - 1.0).abs() <= 1e-12,
        "x = 2 · (1 − 0.5)"
    );
    let post_steps = sim.model().behaviour::<Ramp>(ramp)?.post_steps;
    assert_eq!(post_steps, 11);
    assert_eq!(hybrid.clock().now(), secs(1));
    Ok(())
}

#[test]
fn a_paused_clock_pauses_the_run_until_it_resumes() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(false);
    hybrid.simulation_mut().model_mut().store(ramp, "x")?;
    set_input(hybrid.simulation_mut(), ramp, "u", 1.0)?;
    hybrid.clock_mut().pause();
    let req = request(secs(1), ms(100));
    let status = hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?;
    assert_eq!(
        status,
        HybridRunStatus::Paused {
            at: VirtualTime::ZERO
        }
    );
    assert_eq!(hybrid.clock().now(), VirtualTime::ZERO);
    assert!(times(hybrid.simulation(), ramp).len() <= 1);
    assert!(hybrid.is_running());
    // Still paused: calling again changes nothing.
    assert_eq!(
        hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?,
        status
    );

    hybrid.clock_mut().resume();
    let summary = finish(hybrid.run::<DynError>(&req, &mut generator(), &mut NoHandler, None)?);
    assert_eq!(summary.reached, secs(1));
    assert_eq!(times(hybrid.simulation(), ramp).len(), 11);
    assert!(!hybrid.is_running());
    Ok(())
}

#[test]
fn stop_ends_the_run_at_its_boundary() -> Result<()> {
    let (mut hybrid, ramp) = ramp_bridge(true);
    hybrid
        .fel_mut()
        .schedule(ms(300), 0, SimEvent::tagged("STOP"));
    let mut handler = on_event(|_: &Event, ctx| {
        ctx.stop();
        Ok(())
    });
    let summary = finish(hybrid.run::<DynError>(
        &request(secs(1), ms(100)),
        &mut generator(),
        &mut handler,
        None,
    )?);
    assert!(summary.stopped_by_handler && !summary.stopped_by_observer);
    assert_eq!(summary.reached, ms(300));
    assert_eq!(hybrid.clock().now(), ms(300));
    assert_eq!(times(hybrid.simulation(), ramp).len(), 4);
    Ok(())
}

#[test]
fn the_clock_cap_ends_the_run() -> Result<()> {
    let (mut hybrid, _) =
        ramp_bridge_with(false, SimulationClock::with_max_duration(ms(450)), |_| {
            Ok(())
        });
    let summary = finish(hybrid.run::<DynError>(
        &request(secs(2), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    )?);
    assert_eq!(summary.reached, ms(450));
    Ok(())
}

#[test]
fn invalid_runs_are_typed_errors() -> Result<()> {
    let (mut hybrid, _) = ramp_bridge(true);
    hybrid.clock_mut().advance_to(secs(1))?;
    let stale = hybrid
        .fel_mut()
        .schedule(ms(500), 0, SimEvent::tagged("STALE"));
    let stale = hybrid.fel().get(stale).cloned().expect("pending");
    let r = hybrid.run::<DynError>(
        &request(secs(2), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::EventInPast {
            event: Box::new(stale),
            now: secs(1)
        })
    );
    let r = hybrid.run::<DynError>(
        &request(ms(10), ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(
        r,
        Err(HybridError::EndBeforeStart {
            start: secs(1),
            end: ms(10)
        })
    );
    let r = hybrid.run::<DynError>(
        &request(secs(2), VirtualTime::ZERO),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::InvalidInterval(VirtualTime::ZERO)));
    // Rust only: times that are not whole µs.
    let half = VirtualTime::from_ticks(1_500);
    let r = hybrid.run::<DynError>(
        &request(secs(2), half),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::NotWholeMicros(half)));
    let r = hybrid.run::<DynError>(
        &request(secs(2), ms(100)).with_keyframes(half),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::NotWholeMicros(half)));
    let late = VirtualTime::from_ticks(2_000_000_001);
    let r = hybrid.run::<DynError>(
        &request(late, ms(100)),
        &mut generator(),
        &mut NoHandler,
        None,
    );
    assert_eq!(r, Err(HybridError::NotWholeMicros(late)));
    Ok(())
}

#[test]
fn payload_values_round_trip_bit_exactly() {
    let values = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -0.0,
        0.1 + 0.2,
        f64::from_bits(1),
    ];
    let event = SimEvent::new("P", encode_hybrid_values(&values));
    let back: Vec<u64> = event
        .hybrid_values()
        .expect("values")
        .iter()
        .map(|v| v.to_bits())
        .collect();
    assert_eq!(back, values.map(f64::to_bits));
    assert_eq!(SimEvent::tagged("Q").hybrid_values(), None);
    assert_eq!(SimEvent::new("R", "f64:zz").hybrid_values(), None);
    assert_eq!(decode_hybrid_values("f64:"), Some(vec![]));
    assert_eq!(encode_hybrid_values(&[1.0]), "f64:3ff0000000000000");
}

#[test]
fn the_bridge_is_a_plain_owned_send_value() {
    fn send<T: Send + 'static>() {}
    send::<HybridSimulation>();
    send::<LeafSystem>();
}
