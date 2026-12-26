// Copyright (c) 2026 the Sarita project authors

//! `TimelineScrubber::scrub_with_oracle`: scrubs of runs that decide and draw through a choice oracle
//! (mapping in `tests/test_scrubber.rs`).

mod scrub_support;

use sarita_sim::{
    ChoiceError, ChoiceOracle, ForcingOracle, FutureEventList, RecordingOracle, ReplayError,
    ReplayOracle, ScrubError, ScrubTargets, SimEvent, SimulationClock, TimelineScrubber,
    Xoshiro256StarStar,
};
use scrub_support::{AsOracle, Model, handle, run, us};
use std::collections::BTreeMap;
use std::convert::Infallible;

type Scrubber = TimelineScrubber<SimEvent>;

const ARRIVALS: [u64; 8] = [100, 200, 300, 400, 500, 600, 700, 800];
const KEYFRAMES: [u64; 4] = [0, 255, 455, 655];

fn record_run<O: AsOracle + ChoiceOracle>(oracle: &mut O, end: u64) -> (Model, Scrubber) {
    let mut model = Model::arrivals(&ARRIVALS);
    let mut scrubber = Scrubber::new();
    scrubber.register_resource("cpu");
    run(
        &mut model,
        oracle,
        end,
        &KEYFRAMES,
        &mut |targets, oracle| {
            scrubber
                .capture_keyframe_with_oracle(targets, oracle, BTreeMap::new())
                .unwrap();
        },
    )
    .unwrap();
    (model, scrubber)
}

#[test]
fn a_recording_scrubbed_back_re_records_the_same_suffix() {
    let mut recording = RecordingOracle::seeded(21);
    let (mut model, mut scrubber) = record_run(&mut recording, 900);
    let full = recording.log().clone();
    let pending_at_end = model.pending();
    let cpu_at_end = model.cpu_state();
    assert!(full.entries.len() > 4);

    let keyframe = scrubber.store().nearest_keyframe(us(600)).unwrap();
    assert_eq!(keyframe.virtual_time, us(455));
    let index = keyframe.choice_index.unwrap() as usize;
    scrubber
        .scrub_with_oracle(us(600), &mut model.targets(), &mut recording, false, handle)
        .unwrap();
    assert!(recording.log().entries.len() > index);
    assert_eq!(recording.log().entries[..index], full.entries[..index]);

    // Run on to the end: the log, the pending events and the cpu are the original run's again.
    run(&mut model, &mut recording, 900, &[], &mut |_, _| {}).unwrap();
    assert_eq!(recording.log(), &full);
    assert_eq!(model.pending(), pending_at_end);
    assert_eq!(model.cpu_state(), cpu_at_end);

    // Scrubbing back to the start truncates the log to nothing; running on re-records it all. A scrub forward then
    // needs the log to reach its keyframe's index (it does now).
    scrubber
        .scrub_with_oracle(us(0), &mut model.targets(), &mut recording, false, handle)
        .unwrap();
    assert!(recording.log().entries.is_empty());
    run(&mut model, &mut recording, 900, &[], &mut |_, _| {}).unwrap();
    assert_eq!(recording.log(), &full);
    let result = scrubber
        .scrub_with_oracle(us(900), &mut model.targets(), &mut recording, false, handle)
        .unwrap();
    assert_eq!(recording.log(), &full);
    assert_eq!(
        result.rng.as_ref(),
        Some(recording.generator() as &Xoshiro256StarStar)
    );
}

#[test]
fn a_replay_scrubbed_back_continues_from_the_keyframe_entry() {
    let mut recording = RecordingOracle::seeded(5);
    let (original, _) = record_run(&mut recording, 900);
    let log = recording.into_log();

    let mut replay = ReplayOracle::new(log).unwrap();
    let (mut model, mut scrubber) = record_run(&mut replay, 900);
    assert!(replay.is_complete());
    assert_eq!(model.cpu_state(), original.cpu_state());

    scrubber
        .scrub_with_oracle(us(310), &mut model.targets(), &mut replay, false, handle)
        .unwrap();
    let keyframe = scrubber.store().nearest_keyframe(us(310)).unwrap();
    assert!(replay.choice_index().unwrap() >= keyframe.choice_index.unwrap() as usize);
    assert!(!replay.is_complete());
    scrubber
        .scrub_with_oracle(us(900), &mut model.targets(), &mut replay, false, handle)
        .unwrap();
    assert!(replay.is_complete());
    assert_eq!(model.cpu_state(), original.cpu_state());
    assert_eq!(model.pending(), original.pending());
}

#[test]
fn an_oracle_scrub_needs_a_choice_index_and_changes_nothing_without_one() {
    let mut plain = Xoshiro256StarStar::new(21);
    let (mut model, mut scrubber) = record_run(&mut plain, 300);
    let keyframe = scrubber.store().nearest_keyframe(us(300)).unwrap().clone();
    assert_eq!(keyframe.choice_index, None);
    let before = (model.clock, model.pending(), model.cpu_state());
    let mut recording = RecordingOracle::seeded(21);
    let error = scrubber
        .scrub_with_oracle(us(300), &mut model.targets(), &mut recording, false, handle)
        .unwrap_err();
    assert_eq!(
        error,
        ReplayError::Scrub(ScrubError::KeyframeWithoutChoiceIndex { id: keyframe.id })
    );
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
    assert!(recording.log().entries.is_empty());
    // A plain generator does not count, so it needs no choice index.
    scrubber
        .scrub_with_oracle(us(300), &mut model.targets(), &mut plain, false, handle)
        .unwrap();
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
}

#[test]
fn an_oracle_scrub_needs_a_generator() {
    let mut model = Model::ticks(&[100]);
    let mut scrubber = Scrubber::new();
    let keyframe = scrubber
        .capture_keyframe(&model.targets(), None, BTreeMap::new())
        .unwrap();
    let mut oracle = Xoshiro256StarStar::new(1);
    let error = scrubber
        .scrub_with_oracle(us(200), &mut model.targets(), &mut oracle, false, handle)
        .unwrap_err();
    assert_eq!(
        error,
        ReplayError::Scrub(ScrubError::KeyframeWithoutGenerator { id: keyframe.id })
    );
}

#[test]
fn a_failed_reposition_leaves_the_oracle_and_the_kernel_unchanged() {
    let mut recording = RecordingOracle::seeded(21);
    let (mut model, mut scrubber) = record_run(&mut recording, 900);
    let index = scrubber
        .store()
        .nearest_keyframe(us(700))
        .unwrap()
        .choice_index
        .unwrap();
    assert!(index > 0);
    let before = (model.clock, model.pending(), model.cpu_state());
    let mut short = RecordingOracle::seeded(3);
    let generator_before = short.generator().clone();
    let error = scrubber
        .scrub_with_oracle(us(700), &mut model.targets(), &mut short, false, handle)
        .unwrap_err();
    assert!(matches!(
        error,
        ReplayError::Scrub(ScrubError::Choice(ChoiceError::RepositionOutOfRange { .. }))
    ));
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
    assert_eq!(short.generator(), &generator_before);
}

/// Pops with tie-break choices; returns the tags in dispatch order.
fn tie_run<O: ChoiceOracle>(
    fel: &mut FutureEventList<SimEvent>,
    clock: &mut SimulationClock,
    oracle: &mut O,
) -> Vec<String> {
    let mut order = Vec::new();
    while let Some(event) = fel.pop_choosing_ties(oracle).unwrap() {
        clock.advance_to(event.time).unwrap();
        order.push(event.payload.tag);
    }
    order
}

#[test]
fn a_scrub_choosing_ties_re_records_the_tie_breaks() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    for (t, tag) in [(100, "a"), (100, "b"), (100, "c"), (200, "d"), (200, "e")] {
        fel.schedule(us(t), 0, SimEvent::tagged(tag));
    }
    let mut scrubber = Scrubber::new();
    let forcing = ForcingOracle::new(Xoshiro256StarStar::new(9), BTreeMap::from([(0, 2), (2, 1)]));
    let mut oracle = RecordingOracle::new(forcing, None);
    scrubber
        .capture_keyframe_with_oracle(
            &ScrubTargets::new(&mut clock, &mut fel),
            &mut oracle,
            BTreeMap::new(),
        )
        .unwrap();
    let order = tie_run(&mut fel, &mut clock, &mut oracle);
    assert_eq!(order, ["c", "a", "b", "e", "d"]);
    let full = oracle.log().clone();

    let mut replayed = Vec::new();
    scrubber
        .scrub_with_oracle(
            us(300),
            &mut ScrubTargets::new(&mut clock, &mut fel),
            &mut oracle,
            true,
            |e, _| {
                replayed.push(e.payload.tag);
                Ok::<(), Infallible>(())
            },
        )
        .unwrap();
    assert_eq!(replayed, order);
    assert_eq!(oracle.log(), &full);
}
