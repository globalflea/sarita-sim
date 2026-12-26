// Copyright (c) 2026 the Sarita project authors

//! `SimulationClock`: the Swift reference's `SimulationClockTests` and the Rust additions (cap, pause, snapshot,
//! mode, speed multiplier).
//!
//! | Swift test (SimulationClockTests) | Rust test |
//! | :--- | :--- |
//! | `initialState` | `swift_initial_state` |
//! | `advanceForward` | `swift_advance_forward` |
//! | `incrementalTick` | `swift_incremental_tick` |
//! | `pauseBehavior` | `swift_pause_behavior` |
//! | `virtualTimeFormatting` | `swift_virtual_time_formatting` (Swift's `description` is Rust's `clock_string`; Rust's `Display` prints ns) |

use sarita_sim::{ClockSnapshot, SimError, SimulationClock, SimulationClockMode, VirtualTime};

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

#[test]
fn a_new_clock_has_no_cap_and_is_not_paused() {
    let clock = SimulationClock::new();
    assert_eq!(clock.now(), VirtualTime::ZERO);
    assert_eq!(clock.max_duration(), None);
    assert!(!clock.is_paused());
}

#[test]
fn advance_while_paused_is_a_no_op() {
    let mut clock = SimulationClock::new();
    clock.advance_to(us(10)).expect("forward");
    clock.pause();
    assert!(clock.is_paused());
    assert_eq!(clock.advance_to(us(50)), Ok(us(10)));
    assert_eq!(clock.tick(us(5)), Ok(us(10)));
    assert_eq!(clock.now(), us(10));
    clock.resume();
    assert_eq!(clock.advance_to(us(50)), Ok(us(50)));
}

#[test]
fn advance_ignoring_pause_moves_a_paused_clock_and_stays_monotonic() {
    let mut clock = SimulationClock::new();
    clock.pause();
    assert_eq!(clock.advance_ignoring_pause(us(7)), Ok(us(7)));
    assert!(clock.is_paused());
    assert_eq!(
        clock.advance_ignoring_pause(us(3)),
        Err(SimError::NonMonotonicTime {
            target: 3_000,
            current: 7_000
        })
    );
    assert_eq!(clock.now(), us(7));
}

#[test]
fn cap_applies_to_advance_tick_and_seek() {
    let mut clock = SimulationClock::with_max_duration(us(100));
    assert_eq!(clock.max_duration(), Some(us(100)));
    assert_eq!(clock.advance_to(us(60)), Ok(us(60)));
    assert_eq!(clock.advance_to(us(500)), Ok(us(100)));
    assert_eq!(clock.tick(us(1)), Ok(us(100)));
    clock.seek(us(20));
    assert_eq!(clock.now(), us(20));
    clock.seek(us(1_000));
    assert_eq!(clock.now(), us(100), "cap applies to seek");
}

#[test]
fn tick_advances_by_delta_and_reports_overflow() {
    let mut clock = SimulationClock::new();
    assert_eq!(clock.tick(us(3)), Ok(us(3)));
    assert_eq!(clock.tick(us(4)), Ok(us(7)));
    clock.seek(VirtualTime::MAX);
    assert_eq!(
        clock.tick(VirtualTime::from_ticks(1)),
        Err(SimError::TimeOverflow)
    );
    assert_eq!(clock.now(), VirtualTime::MAX);
}

#[test]
fn seek_rewinds_while_paused() {
    let mut clock = SimulationClock::new();
    clock.advance_to(us(30)).expect("forward");
    clock.pause();
    clock.seek(us(5));
    assert_eq!(clock.now(), us(5));
    assert!(clock.is_paused());
}

#[test]
fn snapshot_and_restore_round_trip_the_time() {
    let mut clock = SimulationClock::with_max_duration(us(100));
    clock.advance_to(us(40)).expect("forward");
    let snapshot = clock.snapshot();
    assert_eq!(
        snapshot,
        ClockSnapshot {
            time: us(40),
            paused: false,
            max_duration: Some(us(100)),
            mode: SimulationClockMode::EventDriven,
            speed_multiplier: 1.0,
        }
    );
    clock.advance_to(us(90)).expect("forward");
    clock.restore(&snapshot);
    assert_eq!(clock.now(), us(40));
    assert_eq!(clock.max_duration(), Some(us(100)));

    let json = serde_json::to_string(&snapshot).expect("encode");
    let decoded: ClockSnapshot = serde_json::from_str(&json).expect("decode");
    assert_eq!(decoded, snapshot);
}

#[test]
fn restore_keeps_the_clocks_own_cap_and_clamps_the_time() {
    let mut uncapped = SimulationClock::new();
    uncapped.advance_to(us(500)).expect("forward");
    let snapshot = uncapped.snapshot();
    assert_eq!(snapshot.max_duration, None);

    let mut capped = SimulationClock::with_max_duration(us(100));
    capped.restore(&snapshot);
    assert_eq!(
        capped.max_duration(),
        Some(us(100)),
        "the cap is not taken from the snapshot"
    );
    assert_eq!(
        capped.now(),
        us(100),
        "the time is clamped to the clock's own cap"
    );

    let mut other_cap = SimulationClock::with_max_duration(us(1_000));
    other_cap.restore(&capped.snapshot());
    assert_eq!(other_cap.max_duration(), Some(us(1_000)));
    assert_eq!(other_cap.now(), us(100));
}

#[test]
fn restore_keeps_pause() {
    let mut clock = SimulationClock::new();
    clock.advance_to(us(10)).expect("forward");
    clock.pause();
    let paused_snapshot = clock.snapshot();
    assert!(paused_snapshot.paused);
    clock.resume();
    clock.advance_to(us(20)).expect("forward");
    clock.restore(&paused_snapshot);
    assert_eq!(clock.now(), us(10));
    assert!(!clock.is_paused(), "the snapshot's flag is informational");

    let running_snapshot = clock.snapshot();
    clock.pause();
    clock.restore(&running_snapshot);
    assert!(clock.is_paused());
}

#[test]
fn reset_returns_to_zero_unpaused_and_keeps_the_cap() {
    let mut clock = SimulationClock::with_max_duration(us(100));
    clock.advance_to(us(50)).expect("forward");
    clock.pause();
    clock.reset();
    assert_eq!(clock.now(), VirtualTime::ZERO);
    assert!(!clock.is_paused());
    assert_eq!(clock.max_duration(), Some(us(100)));
}

#[test]
fn the_clock_stays_copy() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<SimulationClock>();
    assert_copy::<ClockSnapshot>();
}

fn secs(s: f64) -> VirtualTime {
    VirtualTime::from_secs_f64(s).expect("in range")
}

#[test]
fn swift_initial_state() {
    let clock = SimulationClock::new();
    assert_eq!(clock.now(), VirtualTime::ZERO);
    assert!(!clock.is_paused());
    assert_eq!(clock.mode(), SimulationClockMode::EventDriven);
    assert_eq!(clock.speed_multiplier().to_bits(), 1.0f64.to_bits());
}

#[test]
fn swift_advance_forward() {
    let mut clock = SimulationClock::new();
    clock.advance_to(secs(10.5)).expect("forward");
    assert_eq!(clock.now(), secs(10.5));
    clock.advance_to(secs(25.0)).expect("forward");
    assert_eq!(clock.now(), secs(25.0));
}

#[test]
fn swift_incremental_tick() {
    let mut clock = SimulationClock::new();
    clock
        .tick(VirtualTime::from_millis(500).expect("ms"))
        .expect("tick");
    assert_eq!(clock.now(), VirtualTime::from_millis(500).expect("ms"));
    clock.tick(secs(1.5)).expect("tick");
    assert_eq!(clock.now(), secs(2.0));
}

#[test]
fn swift_pause_behavior() {
    let mut clock = SimulationClock::new();
    clock.advance_to(secs(5.0)).expect("forward");
    clock.pause();
    clock.advance_to(secs(10.0)).expect("paused");
    assert_eq!(clock.now(), secs(5.0));
    clock.resume();
    clock.advance_to(secs(10.0)).expect("forward");
    assert_eq!(clock.now(), secs(10.0));
}

#[test]
fn swift_virtual_time_formatting() {
    assert_eq!(secs(3665.250).clock_string(), "01:01:05.250");
    assert_eq!(VirtualTime::ZERO.clock_string(), "00:00:00.000");
}

#[test]
fn step_follows_the_mode_and_the_clock_rules() {
    let mut clock = SimulationClock::with_max_duration(secs(3.0));
    assert_eq!(clock.step(), Ok(secs(1.0)), "event-driven: one second");
    clock.set_mode(SimulationClockMode::Stepped {
        quantum: us(250_000),
    });
    assert_eq!(clock.step(), Ok(us(1_250_000)));
    clock.pause();
    assert_eq!(clock.step(), Ok(us(1_250_000)), "a no-op while paused");
    clock.resume();
    clock.set_mode(SimulationClockMode::Stepped { quantum: secs(5.0) });
    assert_eq!(clock.step(), Ok(secs(3.0)), "clamped to the cap");
    let mut uncapped = SimulationClock::new();
    uncapped.seek(VirtualTime::MAX);
    assert_eq!(uncapped.step(), Err(SimError::TimeOverflow));
}

#[test]
fn configured_clock_and_its_snapshot_carry_mode_and_speed() {
    let stepped = SimulationClockMode::Stepped { quantum: us(10) };
    let mut clock = SimulationClock::configured(us(500), stepped, 2.5, Some(us(100)));
    assert_eq!(
        clock.now(),
        us(100),
        "the initial time is clamped to the cap (SIM-BUG-055)"
    );
    assert_eq!((clock.mode(), clock.speed_multiplier()), (stepped, 2.5));
    let snapshot = clock.snapshot();
    assert_eq!((snapshot.mode, snapshot.speed_multiplier), (stepped, 2.5));
    let json = serde_json::to_string(&snapshot).expect("encode");
    let decoded: ClockSnapshot = serde_json::from_str(&json).expect("decode");
    assert_eq!(decoded, snapshot);

    clock.set_mode(SimulationClockMode::EventDriven);
    clock.set_speed_multiplier(f64::NAN);
    clock.pause();
    clock.restore(&snapshot);
    assert_eq!(
        (clock.mode(), clock.speed_multiplier()),
        (stepped, 2.5),
        "restored, as Swift does"
    );
    assert!(clock.is_paused(), "the pause state is kept");
    clock.reset();
    assert_eq!(
        clock.mode(),
        stepped,
        "reset keeps the mode, as Swift's does"
    );
}

#[test]
fn a_default_snapshot_encodes_as_before_mode_and_speed_existed() {
    let snapshot = SimulationClock::new().snapshot();
    let json = serde_json::to_string(&snapshot).expect("encode");
    assert_eq!(
        json,
        r#"{"time":{"ticks":0},"paused":false,"max_duration":null}"#
    );
    let decoded: ClockSnapshot = serde_json::from_str(&json).expect("decode");
    assert_eq!(decoded, snapshot);
}
