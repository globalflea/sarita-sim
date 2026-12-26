// Copyright (c) 2026 the Sarita project authors

//! `TimelineScrubber`: the Swift reference's scrubber tests and the Rust additions. The oracle scrubs are in
//! `tests/test_scrubber_choices.rs`, the guard tests in `tests/test_scrubber_guards.rs`, the model scrubs (replay
//! exactness, observer, failures) in `tests/test_scrubber_model.rs`, exact doubles in `tests/test_scrubber_exact.rs`, the TLA+ traces in
//! `tests/test_scrub_trace.rs`.
//!
//! | Swift test (file) | Rust test / status |
//! | :--- | :--- |
//! | `testScrubberRewindAndReplay` (CheckpointAndScrubbingTests) | `scrubber_rewinds_and_replays` |
//! | `testScrubberCorruptedKeyframeRejection` (CheckpointAndScrubbingTests) | `a_corrupted_keyframe_is_rejected_and_nothing_changes` |
//! | `nonFiniteValuesSurviveKeyframing` ×5 (CheckpointHardeningTests) | `non_finite_values_survive_capture` (test_scrubber_exact) |
//! | `scrubFromPausedKeyframe` (CheckpointHardeningTests) | `scrub_from_a_paused_keyframe_keeps_the_running_state` |
//! | `scrubWhileUserPaused` (CheckpointHardeningTests) | `scrub_while_paused_moves_time_and_stays_paused` |
//! | `rngRestoredForReplay` (CheckpointHardeningTests) | `restore_and_scrub_hand_back_the_keyframe_generator` |
//! | `zeroRNGSnapshotRejected` (CheckpointHardeningTests) | `a_zero_generator_snapshot_is_rejected` |
//! | `pauseDuringScrubIsKept` (TimelineScrubGuardTests) | `a_pause_made_during_a_scrub_is_kept` (test_scrubber_guards) |
//! | `resumeDuringScrubIsKept` (TimelineScrubGuardTests) | `a_resume_made_during_a_scrub_is_kept` (test_scrubber_guards) |
//! | `movedClockThrowsClockDesync` (TimelineScrubGuardTests) | n/a: single owner; a handler gets a `ReplayContext` that can pause but not move the clock, and nothing else holds it |
//! | `nestedScrubThrowsAlreadyScrubbing` (TimelineScrubGuardTests) | n/a: a scrub holds `&mut self`; `compile_fail` doc-test on `TimelineScrubber` |
//! | `devsScrubReRecords` (ChoiceReplayTests) | `a_recording_scrubbed_back_re_records_the_same_suffix` (test_scrubber_choices) |
//! | `hybridScrubReRecords` (ChoiceReplayTests) | `hybrid_scrub_re_records` (test_choice_replay_hybrid) |
//! | `hybridScrubRepositionsReplay` (ChoiceReplayTests) | `hybrid_scrub_repositions_replay` (test_choice_replay_hybrid); DEVS analogue `a_replay_scrubbed_back_continues_from_the_keyframe_entry` (test_scrubber_choices) |
//! | `scrubNeedsChoiceIndex` (ChoiceReplayTests) | `an_oracle_scrub_needs_a_choice_index_and_changes_nothing_without_one` (test_scrubber_choices) |
//! | `coordinatorInitAndConfiguration` (SimulationScrubberTests) | n/a: UI (playback coordinator) |
//! | `coordinatorPlayPauseAndStepping` (SimulationScrubberTests) | UI; its scrubs: `stepping_forward_and_back_over_events` |
//! | `scrubberViewInstantiation` (SimulationScrubberTests) | n/a: UI |

mod scrub_support;

use sarita_sim::{
    FutureEventList, ReplayError, RequesterId, RngSnapshot, ScrubError, ScrubTargets, SimEvent,
    SimulationClock, SimulationKeyframe, SimulationResource, TimelineScrubber, VirtualTime,
    Xoshiro256StarStar,
};
use scrub_support::{Model, us};
use std::collections::BTreeMap;
use std::convert::Infallible;

type Scrubber = TimelineScrubber<SimEvent>;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

fn none() -> BTreeMap<String, String> {
    BTreeMap::new()
}

fn tags(fel: &FutureEventList<SimEvent>) -> Vec<String> {
    fel.iter().map(|e| e.payload.tag.clone()).collect()
}

#[test]
fn scrubber_rewinds_and_replays() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    let mut cpu = SimulationResource::new("CPU_0", 1).unwrap();
    let mut scrubber = Scrubber::new();
    scrubber.register_resource("CPU_0");
    for (t, tag) in [(100, "JOB_1"), (200, "JOB_2"), (300, "JOB_3")] {
        fel.schedule(ms(t), 0, SimEvent::tagged(tag));
    }
    let mut targets = ScrubTargets::new(&mut clock, &mut fel).with_resource(&mut cpu);
    let kf0 = scrubber.capture_keyframe(&targets, None, none()).unwrap();
    assert_eq!(kf0.virtual_time, VirtualTime::ZERO);

    assert_eq!(targets.fel.pop().unwrap().payload.tag, "JOB_1");
    targets.clock.advance_to(ms(100)).unwrap();
    let cpu = targets.resource_mut("CPU_0").unwrap();
    assert!(cpu.request(RequesterId(1), ms(100)).unwrap());
    targets.clock.advance_to(ms(150)).unwrap();
    let kf1 = scrubber.capture_keyframe(&targets, None, none()).unwrap();
    assert_eq!(kf1.virtual_time, ms(150));
    assert_eq!(kf1.resources["CPU_0"].active_holders.len(), 1);

    assert_eq!(targets.fel.pop().unwrap().payload.tag, "JOB_2");
    targets.clock.advance_to(ms(250)).unwrap();

    let mut seen = Vec::new();
    let reached = scrubber
        .scrub(ms(50), &mut targets, |e, _| {
            seen.push(e.payload.tag);
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(reached.time, ms(50));
    assert_eq!(targets.clock.now(), ms(50));
    assert_eq!(targets.fel.len(), 3);
    assert!(seen.is_empty());
    assert_eq!(targets.resource("CPU_0").unwrap().active_count(), 0);

    let reached = scrubber
        .scrub(ms(220), &mut targets, |e, _| {
            seen.push(e.payload.tag);
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(reached.time, ms(220));
    assert_eq!(seen, ["JOB_2"]);
    assert_eq!(tags(targets.fel), ["JOB_3"]);
    assert_eq!(targets.resource("CPU_0").unwrap().active_count(), 1);
}

#[test]
fn a_corrupted_keyframe_is_rejected_and_nothing_changes() {
    let mut model = Model::ticks(&[100]);
    let mut scrubber = Scrubber::new();
    scrubber.register_resource("cpu");
    let good = scrubber
        .capture_keyframe(&model.targets(), None, none())
        .unwrap();
    let mut bad = good.clone();
    bad.checksum = 99_999;
    model.clock.advance_to(ms(1)).unwrap();
    model.fel.pop();
    let before = (model.clock, model.pending(), model.cpu_state());
    let error = scrubber.restore(&bad, &mut model.targets()).unwrap_err();
    assert_eq!(
        error,
        ScrubError::CorruptedKeyframe {
            id: bad.id,
            expected: 99_999
        }
    );
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
}

#[test]
fn scrub_from_a_paused_keyframe_keeps_the_running_state() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(ms(100), 0, SimEvent::tagged("JOB_1"));
    let mut scrubber = Scrubber::new();
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    targets.clock.pause();
    scrubber.capture_keyframe(&targets, None, none()).unwrap();
    targets.clock.resume();
    let reached = scrubber
        .scrub(ms(150), &mut targets, |_, _| Ok::<(), Infallible>(()))
        .unwrap();
    assert_eq!(reached.time, ms(150));
    assert_eq!(targets.clock.now(), ms(150));
    assert!(targets.fel.is_empty());
    assert!(!targets.clock.is_paused());
}

#[test]
fn scrub_while_paused_moves_time_and_stays_paused() {
    // a paused clock must not make the replay drop events while time stands still.
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(ms(100), 0, SimEvent::tagged("JOB_1"));
    fel.schedule(ms(300), 0, SimEvent::tagged("JOB_2"));
    let mut scrubber = Scrubber::new();
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    scrubber.capture_keyframe(&targets, None, none()).unwrap();
    targets.clock.pause();
    let mut times = Vec::new();
    let reached = scrubber
        .scrub(ms(150), &mut targets, |e, ctx| {
            times.push((e.time, ctx.now()));
            Ok::<(), Infallible>(())
        })
        .unwrap();
    assert_eq!(reached.time, ms(150));
    assert_eq!(times, [(ms(100), ms(100))], "the clock moved to the event");
    assert_eq!(targets.clock.now(), ms(150));
    assert_eq!(tags(targets.fel), ["JOB_2"], "later events are kept");
    assert!(targets.clock.is_paused());
}

#[test]
fn restore_and_scrub_hand_back_the_keyframe_generator() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    for t in [100, 200, 300] {
        fel.schedule(ms(t), 0, SimEvent::tagged("DRAW"));
    }
    let mut scrubber = Scrubber::new();
    let mut rng = Xoshiro256StarStar::new(42);
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    scrubber
        .capture_keyframe(&targets, Some(&rng), none())
        .unwrap();
    let mut original = Vec::new();
    while let Some(event) = targets.fel.pop() {
        targets.clock.advance_to(event.time).unwrap();
        original.push(rng.next_u64());
    }

    let mut draws = Vec::new();
    let result = scrubber
        .scrub(ms(250), &mut targets, |_, ctx| {
            let generator = ctx.generator().as_mut().ok_or("no generator")?;
            draws.push(generator.next_u64());
            Ok::<(), &str>(())
        })
        .unwrap();
    assert_eq!(draws, original[..2]);
    let mut continued = result.rng.unwrap();
    assert_eq!(continued.next_u64(), original[2]);
    let keyframe = scrubber
        .store()
        .nearest_keyframe(VirtualTime::ZERO)
        .unwrap()
        .clone();
    let mut restored = scrubber.restore(&keyframe, &mut targets).unwrap().unwrap();
    assert_eq!(restored.next_u64(), original[0]);
}

#[test]
fn a_zero_generator_snapshot_is_rejected() {
    let mut model = Model::ticks(&[100]);
    let mut scrubber = Scrubber::new();
    let mut kf = scrubber
        .capture_keyframe(&model.targets(), Some(&Xoshiro256StarStar::new(1)), none())
        .unwrap();
    kf.rng = Some(RngSnapshot {
        s0: 0,
        s1: 0,
        s2: 0,
        s3: 0,
    });
    let parts = sarita_sim::KeyframeParts {
        rng: kf.rng,
        ..sarita_sim::KeyframeParts::new(kf.id, kf.virtual_time, 1, kf.clock, kf.fel.clone())
    };
    let kf = SimulationKeyframe::create(parts).unwrap();
    model.fel.pop();
    let error = scrubber.restore(&kf, &mut model.targets()).unwrap_err();
    assert_eq!(error, ScrubError::InvalidGeneratorSnapshot { id: kf.id });
    assert!(model.fel.is_empty(), "nothing restored");
}

#[test]
fn stepping_forward_and_back_over_events() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    let mut scrubber = Scrubber::new();
    let mut targets = ScrubTargets::new(&mut clock, &mut fel);
    scrubber.capture_keyframe(&targets, None, none()).unwrap();
    let secs = |s| VirtualTime::from_secs(s).unwrap();
    targets.fel.schedule(secs(10), 0, SimEvent::tagged("E1"));
    targets.fel.schedule(secs(20), 0, SimEvent::tagged("E2"));
    // The keyframe at 0 holds no events (they were scheduled after it), as in Swift's test.
    let forward = scrubber
        .scrub(secs(10), &mut targets, |_, _| Ok::<(), Infallible>(()))
        .unwrap();
    assert_eq!(forward.time, secs(10));
    let back = scrubber
        .scrub(secs(5), &mut targets, |_, _| Ok::<(), Infallible>(()))
        .unwrap();
    assert_eq!(back.time, secs(5));
    assert!(targets.fel.is_empty());
}

#[test]
fn a_target_before_every_keyframe_is_no_preceding_keyframe() {
    let mut model = Model::ticks(&[100]);
    let mut scrubber = Scrubber::new();
    model.clock.advance_to(us(50)).unwrap();
    scrubber
        .capture_keyframe(&model.targets(), None, none())
        .unwrap();
    let error = scrubber
        .scrub(
            us(10),
            &mut model.targets(),
            |_, _| Ok::<(), Infallible>(()),
        )
        .unwrap_err();
    assert_eq!(
        error,
        ReplayError::Scrub(ScrubError::NoPrecedingKeyframe { target: us(10) })
    );
    assert_eq!(model.clock.now(), us(50));
}
