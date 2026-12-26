// Copyright (c) 2026 the Sarita project authors

//! The pacer (feature `pacer`) on the event-list kernel: the Swift reference's `SimulationPacerTests` with a
//! manual wall clock (exact, no real sleeping), ticks, speed changes, stop, errors; one smoke test on the real clock.
//! Stepped frames, stalls, pause and `run_for` are in `test_pacer_schedule.rs`, the hybrid bridge in
//! `test_pacer_hybrid.rs`.
//!
//! | Swift test                     | Rust test                                       |
//! | :------------------------------------------------------------ | :---------------------------------------------- |
//! | `afapExecution` ("AFAP mode executes events instantaneously") | `afap_mode_executes_events_instantaneously`     |
//! | `liveStimulusInjection`                                       | `live_stimulus_injection_stamps_current_virtual_time` |
//! | `pacerPauseControl` ("Pacer pause stops execution")           | `pacer_pause_stops_execution`                   |
//! | `pacedAcceleratedExecution`                                   | `paced_execution_with_accelerated_speed_multiplier` |

#![cfg(feature = "pacer")]

mod pacer_support;

use pacer_support::{manual, ms, tags, target, wall_ms};
use sarita_sim::pacer::{
    EventListError, EventListTarget, InvalidPacingMode, ManualWallClock, PaceStatus, Pacer,
    PacingMode, SystemWallClock, WallClock,
};
use sarita_sim::{FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime};
use std::time::{Duration, Instant};

#[test]
fn afap_mode_executes_events_instantaneously() {
    let (mut sim, log) = target(
        SimulationClock::new(),
        &[(10_000, "EVENT_1"), (25_000, "EVENT_2")],
    );
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["EVENT_1"]);
    assert_eq!(sim.time().now(), ms(10_000));
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["EVENT_1", "EVENT_2"]);
    assert_eq!(sim.time().now(), ms(25_000));
    let empty = pacer.step(&mut sim).unwrap();
    assert_eq!((empty.status, empty.units), (PaceStatus::Idle, 0));
    assert_eq!(pacer.clock().slept(), Duration::ZERO, "no wall time spent");
}

#[test]
fn live_stimulus_injection_stamps_current_virtual_time() {
    let mut clock = SimulationClock::new();
    clock.advance_to(ms(15_500)).unwrap();
    let (mut sim, log) = target(clock, &[]);
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    let id = sim.inject_now(
        0,
        SimEvent::new("HUMAN_OPERATOR_OVERRIDE", "User clicked emergency stop"),
    );
    let injected = sim.fel().get(id).unwrap();
    assert_eq!(
        (injected.time, injected.payload.tag.as_str()),
        (ms(15_500), "HUMAN_OPERATOR_OVERRIDE")
    );
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(
        log.borrow().as_slice(),
        [("HUMAN_OPERATOR_OVERRIDE".to_owned(), ms(15_500))]
    );
    assert!(sim.fel().is_empty());
}

#[test]
fn pacer_pause_stops_execution() {
    let (mut sim, log) = target(SimulationClock::new(), &[(5_000, "EVENT")]);
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    pacer.pause();
    let blocked = pacer.step(&mut sim).unwrap();
    assert_eq!((blocked.status, blocked.units), (PaceStatus::Paused, 0));
    assert_eq!(pacer.tick(&mut sim).unwrap().status, PaceStatus::Paused);
    assert_eq!(sim.time().now(), VirtualTime::ZERO);
    assert!(tags(&log).is_empty());
    pacer.resume();
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["EVENT"]);
    assert_eq!(sim.time().now(), ms(5_000));
}

/// 100× accelerated: 50 ms of virtual time take exactly 0.5 ms of wall time.
#[test]
fn paced_execution_with_accelerated_speed_multiplier() {
    let (mut sim, log) = target(SimulationClock::new(), &[(50, "QUICK_EVENT")]);
    let mut pacer = manual(PacingMode::Paced { speed: 100.0 });
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["QUICK_EVENT"]);
    assert_eq!(sim.time().now(), ms(50));
    assert_eq!(pacer.clock().slept(), Duration::from_micros(500));
    assert_eq!(pacer.clock().sleeps(), 1);
}

#[test]
fn tick_releases_exactly_what_the_wall_clock_allows() {
    let (mut sim, log) = target(
        SimulationClock::new(),
        &[(1_000, "A"), (2_000, "B"), (3_000, "C")],
    );
    let mut pacer = manual(PacingMode::Paced { speed: 1.0 });
    assert_eq!(pacer.tick(&mut sim).unwrap().status, PaceStatus::OnSchedule);
    pacer.clock_mut().advance(Duration::from_nanos(999_999_999));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 0);
    pacer.clock_mut().advance(Duration::from_nanos(1));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["A"]);
    pacer.clock_mut().advance_to(wall_ms(2_200));
    let report = pacer.tick(&mut sim).unwrap();
    assert_eq!((report.units, report.reached), (1, ms(2_000)));
    assert_eq!(
        pacer.position(),
        Some(ms(2_200)),
        "virtual time released up to the wall clock"
    );
}

#[test]
fn a_speed_change_while_running_applies_from_now_without_a_jump() {
    let (mut sim, log) = target(
        SimulationClock::new(),
        &[(1_000, "A"), (2_000, "B"), (4_000, "C")],
    );
    let mut pacer = manual(PacingMode::Paced { speed: 1.0 });
    pacer.tick(&mut sim).unwrap();
    pacer.clock_mut().advance_to(wall_ms(1_000));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 1);
    pacer.set_mode(PacingMode::Paced { speed: 2.0 }).unwrap();
    // From (wall 1 s, virtual 1 s) at 2×: B (2 s) is due at wall 1.5 s, C (4 s) at wall 2.5 s.
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(pacer.clock().now(), wall_ms(1_500));
    pacer.set_mode(PacingMode::Paced { speed: 0.5 }).unwrap();
    // From (1.5 s, 2 s) at 0.5×: C is due at wall 1.5 + 4 = 5.5 s.
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(pacer.clock().now(), wall_ms(5_500));
    assert_eq!(tags(&log), ["A", "B", "C"]);
}

#[test]
fn stop_is_final() {
    let (mut sim, log) = target(SimulationClock::new(), &[(0, "A")]);
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    assert!(pacer.is_running());
    pacer.stop();
    pacer.resume();
    assert!(pacer.is_stopped() && !pacer.is_running());
    for report in [
        pacer.tick(&mut sim),
        pacer.step(&mut sim),
        pacer.run_for(&mut sim, wall_ms(1)),
    ] {
        assert_eq!(report.unwrap().status, PaceStatus::Stopped);
    }
    assert!(tags(&log).is_empty());
}

/// Under the pacer too, a capped clock leaves the event past the cap pending.
#[test]
fn a_capped_clock_holds_the_event_instead_of_firing_it_early() {
    let (mut sim, log) = target(
        SimulationClock::with_max_duration(ms(5_000)),
        &[(10_000, "LATE")],
    );
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    let report = pacer.tick(&mut sim).unwrap();
    assert_eq!((report.status, report.units), (PaceStatus::Held, 0));
    assert_eq!((sim.time().now(), sim.fel().len()), (ms(5_000), 1));
    assert!(tags(&log).is_empty());
}

#[test]
fn a_handler_error_is_returned() {
    let handler = |_: &Scheduled<SimEvent>, _: &mut FutureEventList<SimEvent>| Err("boom");
    let mut fel = FutureEventList::new();
    fel.schedule(ms(1), 0, SimEvent::tagged("X"));
    let mut sim = EventListTarget::new(SimulationClock::new(), fel, handler);
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    assert_eq!(pacer.tick(&mut sim), Err(EventListError::Handler("boom")));
}

#[test]
fn modes_that_are_not_a_finite_positive_factor_are_errors() {
    for speed in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let err = Pacer::new(ManualWallClock::new(), PacingMode::Paced { speed }).unwrap_err();
        assert!(matches!(err, InvalidPacingMode::Speed(_)));
    }
    let mut pacer = manual(PacingMode::AsFastAsPossible);
    let bad = PacingMode::Stepped { frame_rate_hz: 0.0 };
    assert_eq!(pacer.set_mode(bad), Err(InvalidPacingMode::FrameRate(0.0)));
    assert_eq!(pacer.mode(), PacingMode::AsFastAsPossible, "unchanged");
}

/// The real clock: five events 10 ms of wall time apart at 10×, under 200 ms in all.
#[test]
fn real_clock_smoke() {
    let events: Vec<(u64, &str)> = (1..=5).map(|k| (k * 100, "E")).collect();
    let (mut sim, log) = target(SimulationClock::new(), &events);
    let mut pacer = Pacer::new(SystemWallClock::new(), PacingMode::Paced { speed: 10.0 }).unwrap();
    let start = Instant::now();
    let report = pacer.run_for(&mut sim, wall_ms(150)).unwrap();
    let elapsed = start.elapsed();
    assert_eq!((report.units, report.status), (5, PaceStatus::Idle));
    assert_eq!(log.borrow().len(), 5);
    assert!(
        elapsed >= wall_ms(50),
        "a real clock never wakes early: {elapsed:?}"
    );
    assert!(elapsed < wall_ms(200), "{elapsed:?}");
}
