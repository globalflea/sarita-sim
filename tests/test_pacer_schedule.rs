// Copyright (c) 2026 the Sarita project authors

//! The pacer's schedule (feature `pacer`) on the event-list kernel with a manual wall clock: stepped frames,
//! the stall policy (Swift's: lost time is not caught up), pause, and `run_for`.

#![cfg(feature = "pacer")]

mod pacer_support;

use pacer_support::{manual, ms, tags, target, wall_ms};
use sarita_sim::SimulationClock;
use sarita_sim::pacer::{PaceStatus, PacingMode, WallClock};

#[test]
fn stepped_mode_takes_one_frame_per_later_instant() {
    let events = [(10_000, "A"), (10_000, "A2"), (60_000, "B")];
    let (mut sim, log) = target(SimulationClock::new(), &events);
    let mut pacer = manual(PacingMode::Stepped {
        frame_rate_hz: 50.0,
    });
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(
        pacer.clock().now(),
        wall_ms(20),
        "one frame, whatever the virtual gap"
    );
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(pacer.clock().now(), wall_ms(20), "same instant: no frame");
    assert_eq!(pacer.step(&mut sim).unwrap().units, 1);
    assert_eq!(pacer.clock().now(), wall_ms(40));
    assert_eq!(tags(&log), ["A", "A2", "B"]);
}

#[test]
fn stepped_ticks_release_one_instant_per_elapsed_frame() {
    let events = [(1, "A"), (2, "B"), (3, "C"), (4, "D")];
    let (mut sim, log) = target(SimulationClock::new(), &events);
    let mut pacer = manual(PacingMode::Stepped {
        frame_rate_hz: 10.0,
    });
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 0);
    pacer.clock_mut().advance_to(wall_ms(250));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 2);
    pacer.clock_mut().advance_to(wall_ms(300));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 1);
    assert_eq!(tags(&log), ["A", "B", "C"]);
}

/// Swift's policy: time lost in a stall is not caught up (no burst); lateness within the threshold is.
#[test]
fn a_stall_slips_the_schedule_and_lateness_within_the_threshold_is_caught_up() {
    let events: Vec<(u64, &str)> = (1..=40).map(|k| (k * 100, "E")).collect();
    let (mut sim, log) = target(SimulationClock::new(), &events);
    let mut pacer = manual(PacingMode::Paced { speed: 1.0 });
    pacer.tick(&mut sim).unwrap();
    pacer.clock_mut().advance_to(wall_ms(300));
    let late = pacer.tick(&mut sim).unwrap();
    assert_eq!(
        (late.units, late.slipped),
        (3, false),
        "the event at 0.1 s is 200 ms late: caught up"
    );
    pacer.clock_mut().advance_to(wall_ms(5_300));
    let stalled = pacer.tick(&mut sim).unwrap();
    assert_eq!(
        (stalled.units, stalled.slipped, pacer.slips()),
        (0, true, 1)
    );
    assert_eq!(pacer.position(), Some(ms(300)));
    // Re-anchored at (5.3 s, 0.3 s): the event at 0.4 s is due at wall 5.4 s.
    pacer.clock_mut().advance_to(wall_ms(5_399));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 0);
    pacer.clock_mut().advance_to(wall_ms(5_400));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 1);
    assert_eq!(log.borrow().len(), 4);
}

#[test]
fn paused_wall_time_is_not_caught_up() {
    let (mut sim, log) = target(SimulationClock::new(), &[(1_000, "A"), (2_000, "B")]);
    let mut pacer = manual(PacingMode::Paced { speed: 1.0 });
    pacer.tick(&mut sim).unwrap();
    pacer.clock_mut().advance_to(wall_ms(500));
    pacer.tick(&mut sim).unwrap();
    pacer.pause();
    pacer.clock_mut().advance_to(wall_ms(10_000));
    pacer.resume();
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 0);
    pacer.clock_mut().advance_to(wall_ms(10_500));
    assert_eq!(pacer.tick(&mut sim).unwrap().units, 1);
    assert_eq!((tags(&log), pacer.slips()), (vec!["A".to_owned()], 0));
}

#[test]
fn run_for_sleeps_to_each_event_and_stops_at_the_budget() {
    let events: Vec<(u64, &str)> = (1..=100).map(|k| (k * 10, "E")).collect();
    let (mut sim, log) = target(SimulationClock::new(), &events);
    let mut pacer = manual(PacingMode::Paced { speed: 2.0 });
    let half = pacer.run_for(&mut sim, wall_ms(250)).unwrap();
    assert_eq!((half.units, half.status), (50, PaceStatus::OnSchedule));
    assert_eq!(pacer.clock().now(), wall_ms(250));
    let rest = pacer.run_for(&mut sim, wall_ms(10_000)).unwrap();
    assert_eq!(
        (rest.units, rest.status, rest.reached),
        (50, PaceStatus::Idle, ms(1_000))
    );
    assert_eq!(
        pacer.clock().now(),
        wall_ms(500),
        "returns once idle, at the last event"
    );
    assert_eq!((log.borrow().len(), pacer.slips()), (100, 0));
}
