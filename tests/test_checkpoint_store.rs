// Copyright (c) 2026 the Sarita project authors

//! `CheckpointStore` (in memory): the Swift reference's store test, equal-timestamp ordering, eviction,
//! `discard(after)`, `clear` and ids.
//!
//! | Swift test (file)                                                    | Rust test                                  |
//! | :------------------------------------------------------------------- | :----------------------------------------- |
//! | `testCheckpointStoreLookupAndEviction` (CheckpointAndScrubbingTests) | `lookup_and_eviction`                      |
//!
//! The other Swift checkpoint tests are mapped in `tests/test_keyframe.rs`.

use sarita_sim::{
    CheckpointError, CheckpointStore, FutureEventList, KeyframeId, KeyframeParts, SimEvent,
    SimulationClock, SimulationKeyframe, VirtualTime,
};

type Store = CheckpointStore<SimEvent>;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

fn keyframe(id: u64, at: VirtualTime) -> SimulationKeyframe<SimEvent> {
    let clock = SimulationClock::new().snapshot();
    let fel = FutureEventList::<SimEvent>::new().snapshot();
    SimulationKeyframe::create(KeyframeParts::new(KeyframeId(id), at, id, clock, fel)).unwrap()
}

fn ids<'a>(it: impl Iterator<Item = &'a SimulationKeyframe<SimEvent>>) -> Vec<u64> {
    it.map(|k| k.id.get()).collect()
}

#[test]
fn lookup_and_eviction() {
    let mut store = Store::new(5).unwrap();
    for i in 1..=10 {
        store.record(keyframe(i, ms(i * 100))).unwrap();
    }
    assert_eq!(store.len(), 5);
    assert_eq!(ids(store.all()), vec![6, 7, 8, 9, 10]);
    assert_eq!(store.keyframe(ms(700)).unwrap().sequence_number, 7);
    assert_eq!(
        store.nearest_keyframe(ms(750)).unwrap().virtual_time,
        ms(700)
    );
    assert!(store.nearest_keyframe(ms(300)).is_none());
    assert!(store.keyframe(ms(750)).is_none());
    assert_eq!(
        store.nearest_keyframe(ms(5_000)).unwrap().id,
        KeyframeId(10)
    );
}

/// Equal timestamps keep recording order whether they arrive in time order or not (Swift inserts a late one
/// before its equals), and `nearest` / `keyframe(at)` return the last recorded of them (Swift returns
/// whichever its bisection meets).
#[test]
fn equal_timestamps_keep_recording_order() {
    let mut store = Store::new(100).unwrap();
    store.record(keyframe(1, ms(100))).unwrap();
    store.record(keyframe(2, ms(200))).unwrap();
    store.record(keyframe(3, ms(300))).unwrap();
    store.record(keyframe(4, ms(200))).unwrap(); // out of order, equal to 2
    store.record(keyframe(5, ms(200))).unwrap(); // out of order, equal to 2 and 4
    store.record(keyframe(6, ms(300))).unwrap(); // in order, equal to 3
    assert_eq!(ids(store.all()), vec![1, 2, 4, 5, 3, 6]);
    assert_eq!(store.nearest_keyframe(ms(250)).unwrap().id, KeyframeId(5));
    assert_eq!(store.keyframe(ms(200)).unwrap().id, KeyframeId(5));
    assert_eq!(store.keyframe(ms(300)).unwrap().id, KeyframeId(6));
    // Every store size: the result does not depend on where a bisection would land.
    for n in 1..=12u64 {
        let mut store = Store::new(100).unwrap();
        for i in 0..n {
            store.record(keyframe(i + 1, ms(100))).unwrap();
        }
        assert_eq!(store.nearest_keyframe(ms(100)).unwrap().id, KeyframeId(n));
    }
}

#[test]
fn eviction_drops_the_earliest_times() {
    let mut store = Store::new(3).unwrap();
    for (id, t) in [(1, 300), (2, 100), (3, 200), (4, 400)] {
        store.record(keyframe(id, ms(t))).unwrap();
    }
    assert_eq!(ids(store.all()), vec![3, 1, 4]);
    // A keyframe earlier than all others in a full store is itself evicted (as in Swift).
    store.record(keyframe(5, ms(50))).unwrap();
    assert_eq!(ids(store.all()), vec![3, 1, 4]);
    assert!(store.get(KeyframeId(5)).is_none());
    assert_eq!(store.max_keyframes(), 3);
}

#[test]
fn discard_keeps_keyframes_at_or_before_the_time() {
    let mut store = Store::new(10).unwrap();
    for (id, t) in [(1, 100), (2, 200), (3, 200), (4, 300)] {
        store.record(keyframe(id, ms(t))).unwrap();
    }
    store.discard(ms(200));
    assert_eq!(ids(store.all()), vec![1, 2, 3]);
    store.discard(ms(150));
    assert_eq!(ids(store.all()), vec![1]);
    // A discarded keyframe's id may be recorded again (it is no longer in the store).
    store.record(keyframe(2, ms(200))).unwrap();
    store.clear();
    assert!(store.is_empty());
    assert_eq!(store.len(), 0);
    assert!(store.nearest_keyframe(VirtualTime::MAX).is_none());
}

#[test]
fn ids_are_never_reissued_and_duplicates_are_rejected() {
    assert_eq!(Store::new(0).unwrap_err(), CheckpointError::ZeroCapacity);
    let mut store = Store::new(2).unwrap();
    let a = store.issue_id();
    assert_eq!(a, KeyframeId(1));
    store.record(keyframe(10, ms(1))).unwrap();
    assert_eq!(
        store.record(keyframe(10, ms(2))),
        Err(CheckpointError::DuplicateId(KeyframeId(10)))
    );
    assert_eq!(store.len(), 1);
    assert_eq!(store.issue_id(), KeyframeId(11));
    store.clear();
    assert_eq!(store.issue_id(), KeyframeId(12));
    assert_eq!(store.get(KeyframeId(10)), None);
}
