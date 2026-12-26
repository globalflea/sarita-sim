// Copyright (c) 2026 the Sarita project authors

//! The Swift `TimelineScrubGuardTests` that apply in Rust: the user's pause or resume made during a scrub is kept
//! (TimelineScrub.tla, `PauseKept`). The other two (`clockDesync`, `alreadyScrubbing`) cannot arise; see the mapping
//! in `tests/test_scrubber.rs`. Also: a scrub on a capped clock equals a fresh run (the event past the cap
//! stays pending).

use sarita_sim::{
    FutureEventList, ScrubTargets, SimEvent, SimulationClock, TimelineScrubber, VirtualTime,
    Xoshiro256StarStar, step_next,
};
use std::collections::BTreeMap;
use std::convert::Infallible;

type Scrubber = TimelineScrubber<SimEvent>;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

fn none() -> BTreeMap<String, String> {
    BTreeMap::new()
}

/// Clock at 0, events at 100 and 200 ms, a keyframe of that state (Swift `makeScrubber`).
fn guard_setup() -> (Scrubber, SimulationClock, FutureEventList<SimEvent>) {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(ms(100), 0, SimEvent::tagged("JOB_1"));
    fel.schedule(ms(200), 0, SimEvent::tagged("JOB_2"));
    let mut scrubber = Scrubber::new();
    scrubber
        .capture_keyframe(&ScrubTargets::new(&mut clock, &mut fel), None, none())
        .unwrap();
    (scrubber, clock, fel)
}

#[test]
fn a_pause_made_during_a_scrub_is_kept() {
    let (mut scrubber, mut clock, mut fel) = guard_setup();
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    let result = scrubber
        .scrub(ms(250), &mut targets, |e, ctx| {
            if e.payload.tag == "JOB_1" {
                ctx.pause();
            }
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(result.time, ms(250));
    assert_eq!(targets.clock.now(), ms(250));
    assert!(targets.fel.is_empty());
    assert!(targets.clock.is_paused());
}

#[test]
fn a_resume_made_during_a_scrub_is_kept() {
    let (mut scrubber, mut clock, mut fel) = guard_setup();
    clock.pause();
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    scrubber
        .scrub(ms(250), &mut targets, |e, ctx| {
            if e.payload.tag == "JOB_1" {
                ctx.resume();
            }
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(targets.clock.now(), ms(250));
    assert!(!targets.clock.is_paused());
}

/// Clock capped at 500 ms, events at 300 and 800 ms, a keyframe at 0 (with `rng`, if given).
fn capped_setup(
    rng: Option<&Xoshiro256StarStar>,
) -> (Scrubber, SimulationClock, FutureEventList<SimEvent>) {
    let mut clock = SimulationClock::with_max_duration(ms(500));
    let mut fel = FutureEventList::new();
    fel.schedule(ms(300), 0, SimEvent::tagged("A"));
    fel.schedule(ms(800), 0, SimEvent::tagged("B"));
    let mut scrubber = Scrubber::new();
    scrubber
        .capture_keyframe(&ScrubTargets::new(&mut clock, &mut fel), rng, none())
        .unwrap();
    (scrubber, clock, fel)
}

/// What a run leaves: the handled tags, the clock's time and the pending tags.
type Outcome = (Vec<String>, VirtualTime, Vec<String>);

fn pending(fel: &FutureEventList<SimEvent>) -> Vec<String> {
    fel.iter().map(|e| e.payload.tag.clone()).collect()
}

/// A fresh run of the capped setup: `step_next` until it stops (the 800 ms event stays pending).
fn fresh_capped_run() -> Outcome {
    let (_, mut clock, mut fel) = capped_setup(None);
    let mut handled = Vec::new();
    while let Some(event) = step_next(&mut clock, &mut fel).unwrap() {
        handled.push(event.payload.tag);
    }
    (handled, clock.now(), pending(&fel))
}

/// Swift's replay pops the 800 ms event and handles it at the cap;
/// the Rust replay stops at the cap, leaves it pending and reports the time reached, as a fresh run does.
#[test]
fn a_scrub_on_a_capped_clock_equals_a_fresh_run() {
    let fresh = fresh_capped_run();
    assert_eq!(fresh, (vec!["A".to_owned()], ms(500), vec!["B".to_owned()]));

    let (mut scrubber, mut clock, mut fel) = capped_setup(None);
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    let mut handled = Vec::new();
    let result = scrubber
        .scrub(ms(1000), &mut targets, |e, _| {
            handled.push(e.payload.tag);
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(result.time, ms(500));
    assert_eq!((handled, clock.now(), pending(&fel)), fresh);
}

#[test]
fn an_oracle_scrub_on_a_capped_clock_equals_a_fresh_run() {
    for choosing_ties in [false, true] {
        let g = Xoshiro256StarStar::new(7);
        let (mut scrubber, mut clock, mut fel) = capped_setup(Some(&g));
        let mut targets = ScrubTargets::new(&mut clock, &mut fel);
        let mut oracle = g.clone();
        let mut handled = Vec::new();
        let result = scrubber
            .scrub_with_oracle(
                ms(1000),
                &mut targets,
                &mut oracle,
                choosing_ties,
                |e, _| {
                    handled.push(e.payload.tag);
                    Ok::<(), Infallible>(())
                },
            )
            .unwrap();
        assert_eq!(result.time, ms(500));
        assert_eq!((handled, clock.now(), pending(&fel)), fresh_capped_run());
    }
}
