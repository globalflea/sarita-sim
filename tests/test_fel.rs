// Copyright (c) 2026 the Sarita project authors

//! `FutureEventList` behaviour, ported from the Swift reference.
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `FutureEventListTests.chronologicalDispatch` | `events_pop_in_time_order` |
//! | `FutureEventListTests.stableTieBreaking` | `equal_times_pop_first_in_first_out` |
//! | `FutureEventListTests.priorityOrdering` | `lower_priority_values_pop_first` |
//! | `FutureEventListTests.eventCancellation` | `a_cancelled_event_never_pops` |
//! | `FutureEventListCancelTests.cancelAfterPop` | `cancelling_an_event_that_already_fired_changes_nothing` |
//! | `FutureEventListCancelTests.cancelUnknown` | `cancelling_an_unknown_id_changes_nothing` |
//! | `FutureEventListCancelTests.cancelTwice` | `cancelling_twice_counts_once` |
//! | `FutureEventListCancelTests.countExact` | `len_stays_exact_over_mixed_calls` |
//! | `FutureEventListCancelTests.snapshotWithPendingCancellations` | `snapshot_and_restore_with_cancellations` |
//! | `FutureEventListCancelTests.restoreFiltersTombstones` | n/a: no tombstones; a snapshot has no cancelled ids |
//! | `FutureEventListCancelTests.rescheduleCancelled` | n/a: no API schedules an existing event; ids are never reused |
//! | `FutureEventListCancelTests.tieBreakPopKeepsCount` | `test_fel_ties::tie_break_pop_keeps_cancellation_bookkeeping` |

use sarita_sim::{
    EventId, FutureEventList, FutureEventListSnapshot, Scheduled, SimError, SimEvent, VirtualTime,
};

fn secs(s: f64) -> VirtualTime {
    VirtualTime::from_secs_f64(s).expect("valid")
}

fn tag(event: Option<Scheduled<SimEvent>>) -> Option<String> {
    event.map(|e| e.payload.tag)
}

fn schedule(fel: &mut FutureEventList<SimEvent>, at: f64, priority: i32, name: &str) -> EventId {
    fel.schedule(secs(at), priority, SimEvent::tagged(name))
}

#[test]
fn events_pop_in_time_order() {
    let mut fel = FutureEventList::new();
    schedule(&mut fel, 10.0, 0, "EVENT_10");
    schedule(&mut fel, 2.0, 0, "EVENT_2");
    schedule(&mut fel, 5.5, 0, "EVENT_5_5");
    assert_eq!(tag(fel.pop()).as_deref(), Some("EVENT_2"));
    assert_eq!(tag(fel.pop()).as_deref(), Some("EVENT_5_5"));
    assert_eq!(tag(fel.pop()).as_deref(), Some("EVENT_10"));
    assert_eq!(fel.pop(), None);
}

#[test]
fn equal_times_pop_first_in_first_out() {
    let mut fel = FutureEventList::new();
    for name in ["FIRST", "SECOND", "THIRD"] {
        schedule(&mut fel, 1.0, 0, name);
    }
    for name in ["FIRST", "SECOND", "THIRD"] {
        assert_eq!(tag(fel.pop()).as_deref(), Some(name));
    }
}

#[test]
fn lower_priority_values_pop_first() {
    let mut fel = FutureEventList::new();
    schedule(&mut fel, 1.0, 2, "LOW_PRIORITY");
    schedule(&mut fel, 1.0, 0, "HIGH_PRIORITY");
    schedule(&mut fel, 1.0, 1, "MEDIUM_PRIORITY");
    for name in ["HIGH_PRIORITY", "MEDIUM_PRIORITY", "LOW_PRIORITY"] {
        assert_eq!(tag(fel.pop()).as_deref(), Some(name));
    }
}

#[test]
fn a_cancelled_event_never_pops() {
    let mut fel = FutureEventList::new();
    let ev1 = schedule(&mut fel, 1.0, 0, "KEEP_1");
    let ev2 = schedule(&mut fel, 2.0, 0, "CANCEL_ME");
    let ev3 = schedule(&mut fel, 3.0, 0, "KEEP_2");
    assert!(fel.cancel(ev2));
    assert_eq!(fel.pop().map(|e| e.id), Some(ev1));
    assert_eq!(fel.pop().map(|e| e.id), Some(ev3));
    assert_eq!(fel.pop(), None);
}

#[test]
fn cancelling_an_event_that_already_fired_changes_nothing() {
    let mut fel = FutureEventList::new();
    let a = schedule(&mut fel, 1.0, 0, "A");
    schedule(&mut fel, 2.0, 0, "B");
    assert_eq!(fel.pop().map(|e| e.id), Some(a));
    assert!(!fel.cancel(a));
    assert_eq!(fel.len(), 1);
    assert_eq!(tag(fel.pop()).as_deref(), Some("B"));
    assert_eq!(fel.len(), 0);
    assert!(fel.is_empty());
}

#[test]
fn cancelling_an_unknown_id_changes_nothing() {
    let mut fel = FutureEventList::new();
    assert!(!fel.cancel(EventId::from_raw(77)));
    assert_eq!(fel.len(), 0);
    schedule(&mut fel, 1.0, 0, "A");
    assert!(!fel.cancel(EventId::from_raw(77)));
    assert_eq!(fel.len(), 1);
    assert_eq!(tag(fel.pop()).as_deref(), Some("A"));
    assert_eq!(fel.len(), 0);
}

#[test]
fn cancelling_twice_counts_once() {
    let mut fel = FutureEventList::new();
    let a = schedule(&mut fel, 1.0, 0, "A");
    schedule(&mut fel, 2.0, 0, "B");
    assert!(fel.cancel(a));
    assert!(!fel.cancel(a));
    assert_eq!(fel.len(), 1);
    assert_eq!(tag(fel.pop()).as_deref(), Some("B"));
    assert_eq!(fel.len(), 0);
    assert_eq!(fel.pop(), None);
}

#[test]
fn len_stays_exact_over_mixed_calls() {
    let mut fel = FutureEventList::new();
    let ids: Vec<EventId> = (1..=5)
        .map(|i| schedule(&mut fel, f64::from(i), 0, &format!("E{i}")))
        .collect();
    fel.cancel(ids[1]);
    assert_eq!(tag(fel.pop()).as_deref(), Some("E1"));
    fel.cancel(ids[0]);
    fel.cancel(ids[3]);
    fel.cancel(ids[3]);
    assert_eq!(fel.len(), 2);
    assert_eq!(tag(fel.pop()).as_deref(), Some("E3"));
    assert_eq!(tag(fel.pop()).as_deref(), Some("E5"));
    assert_eq!(fel.len(), 0);
    schedule(&mut fel, 9.0, 0, "F");
    assert_eq!(fel.len(), 1);
}

#[test]
fn snapshot_and_restore_with_cancellations() {
    let mut fel = FutureEventList::new();
    let a = schedule(&mut fel, 1.0, 0, "A");
    let b = schedule(&mut fel, 2.0, 0, "B");
    schedule(&mut fel, 2.0, 0, "C");
    fel.cancel(b);
    fel.cancel(EventId::from_raw(999));

    let snap = fel.snapshot();
    let mut tags: Vec<&str> = snap
        .pending
        .iter()
        .map(|e| e.payload.tag.as_str())
        .collect();
    tags.sort_unstable();
    assert_eq!(tags, ["A", "C"]);

    let mut restored = FutureEventList::new();
    schedule(&mut restored, 5.0, 0, "STALE");
    restored.restore(&snap).expect("valid snapshot");
    assert_eq!(restored.len(), 2);
    assert!(!restored.cancel(b), "not in the snapshot");
    assert!(restored.cancel(a));
    assert_eq!(restored.len(), 1);
    let d = schedule(&mut restored, 2.0, 0, "D");
    assert_eq!(
        restored.get(d).map(|e| e.sequence),
        Some(4),
        "counter restored, FIFO after C"
    );
    assert_eq!(tag(restored.pop()).as_deref(), Some("C"));
    assert_eq!(tag(restored.pop()).as_deref(), Some("D"));
    assert_eq!(restored.len(), 0);
}

#[test]
fn ids_are_never_reused_across_clear_and_restore_but_the_sequence_resets_on_clear() {
    let mut fel = FutureEventList::new();
    let a = schedule(&mut fel, 1.0, 0, "A");
    assert_eq!(a, EventId::from_raw(1));
    let snap = fel.snapshot();
    schedule(&mut fel, 1.0, 0, "B");
    fel.clear();
    assert!(fel.is_empty());
    assert_eq!(fel.sequence_counter(), 0);
    let c = schedule(&mut fel, 1.0, 0, "C");
    assert_eq!(c, EventId::from_raw(3));
    assert_eq!(
        fel.get(c).map(|e| e.sequence),
        Some(1),
        "Swift resets its sequence on clear"
    );
    fel.restore(&snap).expect("valid");
    assert_eq!(
        fel.next_id(),
        EventId::from_raw(4),
        "max of own and snapshot's counter"
    );
    assert_eq!(schedule(&mut fel, 1.0, 0, "D"), EventId::from_raw(4));
}

#[test]
fn an_inconsistent_snapshot_is_refused_and_changes_nothing() {
    let mut source = FutureEventList::new();
    schedule(&mut source, 1.0, 0, "A");
    let good = source.snapshot();
    let mut fel = FutureEventList::new();
    schedule(&mut fel, 3.0, 0, "KEEP");
    let before = fel.clone();

    let mut repeated = good.clone();
    repeated.pending.push(repeated.pending[0].clone());
    let past_next = FutureEventListSnapshot {
        next_id: 1,
        ..good.clone()
    };
    let huge = FutureEventListSnapshot {
        sequence_counter: u64::MAX,
        ..good
    };
    for bad in [repeated, past_next, huge] {
        assert!(matches!(
            fel.restore(&bad),
            Err(SimError::InvalidCheckpoint(_))
        ));
        assert_eq!(fel, before);
    }
}

#[test]
fn pop_due_next_due_and_pending_times() {
    let mut fel = FutureEventList::new();
    assert_eq!(fel.next_due(), None);
    schedule(&mut fel, 3.0, 0, "C");
    schedule(&mut fel, 1.0, 5, "A");
    schedule(&mut fel, 2.0, 0, "B");
    assert_eq!(fel.pending_times(), [secs(1.0), secs(2.0), secs(3.0)]);
    assert_eq!(fel.next_due(), Some(secs(1.0)));
    assert_eq!(fel.pop_due(secs(0.5)), None);
    assert_eq!(tag(fel.pop_due(secs(1.0))).as_deref(), Some("A"));
    assert_eq!(tag(fel.pop_due(secs(9.0))).as_deref(), Some("B"));
    assert_eq!(fel.len(), 1);
}

#[test]
fn snapshots_round_trip_through_json() {
    let mut fel = FutureEventList::new();
    fel.schedule(secs(1.0), -3, SimEvent::new("T", "with text"));
    schedule(&mut fel, 0.5, 0, "U");
    let snap = fel.snapshot();
    let json = serde_json::to_string(&snap).expect("encode");
    let decoded: FutureEventListSnapshot<SimEvent> = serde_json::from_str(&json).expect("decode");
    assert_eq!(decoded, snap);
    let mut other = FutureEventList::new();
    other.restore(&decoded).expect("valid");
    assert_eq!(other.snapshot(), snap);
}

#[test]
fn display_matches_the_swift_description() {
    let mut fel = FutureEventList::new();
    fel.schedule(secs(3_725.5), 2, SimEvent::new("ORDER_FILL", "x"));
    let event = fel.pop().expect("one");
    assert_eq!(
        event.to_string(),
        "SimulationEvent(time: 01:02:05.500, prio: 2, seq: 1, tag: 'ORDER_FILL')"
    );
    assert_eq!(event.id.to_string(), "#1");
}

#[test]
fn a_seeded_scenario_runs_identically_twice() {
    fn run() -> Vec<(u64, u64, u64, String)> {
        let mut rng = sarita_sim::Xoshiro256StarStar::new(42);
        let mut fel = FutureEventList::new();
        let mut out = Vec::new();
        for i in 0..300u64 {
            let t = VirtualTime::from_micros(rng.next_u64() % 50).expect("small");
            let id = fel.schedule(
                t,
                (rng.next_u64() % 3) as i32,
                SimEvent::tagged(format!("e{i}")),
            );
            if rng.next_u64().is_multiple_of(4) {
                fel.cancel(EventId::from_raw(
                    id.get().saturating_sub(rng.next_u64() % 5),
                ));
            }
            if rng.next_u64().is_multiple_of(3)
                && let Some(e) = fel.pop()
            {
                out.push((e.id.get(), e.time.ticks(), e.sequence, e.payload.tag));
            }
        }
        while let Some(e) = fel.pop() {
            out.push((e.id.get(), e.time.ticks(), e.sequence, e.payload.tag));
        }
        out
    }
    assert_eq!(run(), run());
}
