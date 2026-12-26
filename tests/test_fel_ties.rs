// Copyright (c) 2026 the Sarita project authors

//! Opt-in tie-breaks (`FutureEventList::pop_choosing_ties`) and a caller-defined tie policy.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `TieBreakTests.naturalEqualsFIFO` | `the_natural_outcome_pops_as_pop_does_and_logs_one_point_per_tie` |
//! | `TieBreakTests.forcedPermutation` | `forced_choices_pop_in_that_order_and_keep_sequences` |
//! | `TieBreakTests.cancellationAndFailure` | `cancelled_events_take_no_part_and_a_failed_choice_keeps_every_event` |
//! | `FutureEventListCancelTests.tieBreakPopKeepsCount` | `tie_break_pop_keeps_cancellation_bookkeeping` |
//! | `ChoiceOracleTests` (the other six) | `tests/test_choice_oracles.rs` (mapping there) |

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceLog, ChoiceOracle, ChoicePoint, ForcingOracle, FutureEventList,
    LinkProperties, RecordingOracle, ReplayOracle, RngSnapshot, Scheduled, SimEvent, VirtualTime,
    Xoshiro256StarStar,
};
use std::collections::BTreeMap;

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

/// Z at 50 µs; A, B, C tied at 100 µs priority 0; D at 100 µs priority 1; E, F tied at 200 µs.
fn make_fel() -> (FutureEventList<SimEvent>, BTreeMap<String, u64>) {
    let mut fel = FutureEventList::new();
    let mut seqs = BTreeMap::new();
    for (t, p, tag) in [
        (100, 0, "A"),
        (200, 0, "E"),
        (100, 1, "D"),
        (100, 0, "B"),
        (50, 0, "Z"),
        (100, 0, "C"),
        (200, 0, "F"),
    ] {
        let id = fel.schedule(us(t), p, SimEvent::tagged(tag));
        seqs.insert(tag.to_owned(), fel.get(id).map_or(0, |e| e.sequence));
    }
    (fel, seqs)
}

fn drain(
    fel: &mut FutureEventList<SimEvent>,
    oracle: &mut dyn ChoiceOracle,
) -> Result<Vec<Scheduled<SimEvent>>, ChoiceError> {
    let mut popped = Vec::new();
    while let Some(event) = fel.pop_choosing_ties(oracle)? {
        popped.push(event);
    }
    Ok(popped)
}

fn tags(events: &[Scheduled<SimEvent>]) -> Vec<&str> {
    events.iter().map(|e| e.payload.tag.as_str()).collect()
}

fn tie(site: &str, arity: usize) -> ChoicePoint {
    ChoicePoint::new(ChoiceKind::TieBreak, site, arity)
}

#[test]
fn the_natural_outcome_pops_as_pop_does_and_logs_one_point_per_tie() {
    let (mut plain, _) = make_fel();
    let mut fifo = Vec::new();
    while let Some(event) = plain.pop() {
        fifo.push(event.payload.tag);
    }
    assert_eq!(fifo, ["Z", "A", "B", "C", "D", "E", "F"]);

    let (mut fel, _) = make_fel();
    let mut recording = RecordingOracle::seeded(1);
    assert_eq!(tags(&drain(&mut fel, &mut recording).expect("drain")), fifo);
    let points: Vec<ChoicePoint> = recording
        .log()
        .entries
        .iter()
        .map(|e| e.point.clone())
        .collect();
    assert_eq!(
        points,
        [
            tie("t=100µs/p=0", 3),
            tie("t=100µs/p=0", 2),
            tie("t=200µs/p=0", 2)
        ]
    );
    assert_eq!(recording.log().outcomes(), [0, 0, 0]);
}

#[test]
fn forced_choices_pop_in_that_order_and_keep_sequences() {
    let (mut fel, seqs) = make_fel();
    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[2, 1, 1]);
    let popped = drain(&mut fel, &mut forcing).expect("drain");
    assert_eq!(tags(&popped), ["Z", "C", "B", "A", "D", "F", "E"]);
    assert!(
        popped
            .iter()
            .all(|e| Some(&e.sequence) == seqs.get(&e.payload.tag))
    );
}

#[test]
fn forcing_outcome_k_pops_the_kth_tied_event() {
    for k in 0..3 {
        let (mut fel, _) = make_fel();
        fel.pop(); // Z
        let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[k]);
        let event = fel
            .pop_choosing_ties(&mut forcing)
            .expect("choice")
            .expect("event");
        assert_eq!(event.payload.tag, ["A", "B", "C"][k]);
        assert_eq!(fel.len(), 5);
    }
}

#[test]
fn cancelled_events_take_no_part_and_a_failed_choice_keeps_every_event() {
    let (mut fel, _) = make_fel();
    let b = fel
        .iter()
        .find(|e| e.payload.tag == "B")
        .map(|e| e.id)
        .expect("B");
    fel.cancel(b);
    fel.pop(); // Z
    let mut recording = RecordingOracle::seeded(1);
    let first = fel.pop_choosing_ties(&mut recording).expect("choice");
    assert_eq!(first.map(|e| e.payload.tag).as_deref(), Some("A"));
    assert_eq!(
        recording.log().entries.first().map(|e| e.point.arity),
        Some(2)
    );

    let empty_log = ChoiceLog::new(
        None,
        RngSnapshot {
            s0: 1,
            s1: 0,
            s2: 0,
            s3: 0,
        },
    );
    let mut exhausted = ReplayOracle::new(empty_log).expect("valid");
    let (mut fresh, _) = make_fel();
    fresh.pop(); // Z
    let before = fresh.clone();
    assert_eq!(
        fresh.pop_choosing_ties(&mut exhausted),
        Err(ChoiceError::LogExhausted { index: 0 })
    );
    assert_eq!(fresh.len(), 6);
    assert_eq!(fresh, before, "every tied event still pending, unchanged");
    assert_eq!(fresh.pop().map(|e| e.payload.tag).as_deref(), Some("A"));
}

#[test]
fn an_out_of_range_forced_outcome_is_an_error_and_keeps_every_event() {
    let (mut fel, _) = make_fel();
    fel.pop(); // Z
    let before = fel.clone();
    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[3]);
    assert!(matches!(
        fel.pop_choosing_ties(&mut forcing),
        Err(ChoiceError::OutcomeOutOfRange {
            outcome: 3,
            index: Some(0),
            ..
        })
    ));
    assert_eq!(fel, before);
}

#[test]
fn tie_break_pop_keeps_cancellation_bookkeeping() {
    let mut fel = FutureEventList::new();
    let a = fel.schedule(us(1_000_000), 0, SimEvent::tagged("A"));
    fel.schedule(us(1_000_000), 0, SimEvent::tagged("B"));
    let c = fel.schedule(us(1_000_000), 0, SimEvent::tagged("C"));
    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[2]);
    assert_eq!(
        fel.pop_choosing_ties(&mut forcing)
            .expect("ok")
            .map(|e| e.id),
        Some(c)
    );
    assert!(!fel.cancel(c), "fired");
    assert_eq!(fel.len(), 2);
    assert!(fel.cancel(a), "still pending");
    assert_eq!(fel.len(), 1);
    assert_eq!(fel.pop().map(|e| e.payload.tag).as_deref(), Some("B"));
    assert_eq!(fel.len(), 0);
}

#[test]
fn a_single_event_is_no_choice_point_and_sub_microsecond_sites_print_nanoseconds() {
    let mut fel = FutureEventList::new();
    fel.schedule(us(5), 0, SimEvent::tagged("alone"));
    fel.schedule(VirtualTime::from_ticks(7_250), -1, SimEvent::tagged("x"));
    fel.schedule(VirtualTime::from_ticks(7_250), -1, SimEvent::tagged("y"));
    let mut recording = RecordingOracle::seeded(3);
    let popped = drain(&mut fel, &mut recording).expect("drain");
    assert_eq!(tags(&popped), ["alone", "x", "y"]);
    let points: Vec<ChoicePoint> = recording
        .log()
        .entries
        .iter()
        .map(|e| e.point.clone())
        .collect();
    assert_eq!(points, [tie("t=7250ns/p=-1", 2)]);
}

/// Pops with ties explored, routing a lossy packet after each pop: the generator words drawn.
fn draws_with(oracle: &mut dyn ChoiceOracle, explore: bool) -> (Vec<String>, Vec<RngSnapshot>) {
    let (mut fel, _) = make_fel();
    let link = LinkProperties::new(us(10), us(3), 0.5);
    let mut order = Vec::new();
    let mut states = Vec::new();
    loop {
        let event = if explore {
            fel.pop_choosing_ties(oracle).expect("choice")
        } else {
            fel.pop()
        };
        let Some(event) = event else { break };
        link.route("a", "b", event.time, oracle).expect("route");
        order.push(event.payload.tag);
        states.push(RngSnapshot::of(oracle.generator()));
    }
    (order, states)
}

#[test]
fn exploring_ties_consumes_the_same_draws_whatever_the_outcome() {
    let (_, plain) = draws_with(&mut Xoshiro256StarStar::new(9), false);
    let mut recording = RecordingOracle::seeded(9);
    let (natural_order, natural) = draws_with(&mut recording, true);
    assert_eq!(natural, plain, "alignment rule: ties draw nothing");

    // Force the first tie (choice 1, after the drop decision for Z) and replay the forced run: the same draws, a
    // different order.
    let mut forced = RecordingOracle::new(
        ForcingOracle::new(Xoshiro256StarStar::new(9), BTreeMap::from([(1, 2)])),
        Some(9),
    );
    let (forced_order, forced_states) = draws_with(&mut forced, true);
    assert_eq!(forced_states, plain);
    assert_ne!(forced_order, natural_order);

    let mut replay = ReplayOracle::new(forced.into_log()).expect("valid");
    let (replayed_order, replayed_states) = draws_with(&mut replay, true);
    assert_eq!(
        (replayed_order, replayed_states),
        (forced_order, forced_states)
    );
    assert!(replay.is_complete());
}
