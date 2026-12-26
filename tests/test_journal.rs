// Copyright (c) 2026 the Sarita project authors

//! The checkpoint journal (feature `journal`): the Swift reference's WAL checkpoint tests, recovery of the
//! exact store (eviction, discard, clear, equal times, ids), reopen and continue, and attach errors. Damage and
//! tears are in `tests/test_journal_damage.rs`, the proptest in `tests/test_journal_props.rs`, the scrubber in
//! `tests/test_journal_scrub.rs`.
//!
//! | Swift test (WALCheckpointTests) | Rust test |
//! | :--- | :--- |
//! | `testWALPersistence` | `persists_keyframes_to_segment_files` |
//! | `testWALRecoveryAndIntegrity` | `recovers_keyframes_and_verifies_checksums` |
//! | `testScrubberWithWALRecoveredStore` | `a_scrubber_restores_from_a_recovered_store` (test_journal_scrub) |

#![cfg(feature = "journal")]

mod journal_support;

use journal_support::{Store, TempDir, keyframe, ms, segment_bytes, segments};
use sarita_sim::checkpoint::{JournalError, JournalOptions};
use sarita_sim::{
    CheckpointError, FutureEventList, KeyframeId, KeyframeParts, SimEvent, SimulationClock,
    SimulationKeyframe, WALSyncPolicy,
};
use std::collections::BTreeMap;

fn always() -> JournalOptions {
    JournalOptions::with_sync_policy(WALSyncPolicy::Always)
}

fn ids(store: &Store) -> Vec<u64> {
    store.all().map(|k| k.id.get()).collect()
}

#[test]
fn persists_keyframes_to_segment_files() {
    let dir = TempDir::new("persist");
    let mut store = Store::new(10).unwrap();
    store.attach_journal(dir.path(), always()).unwrap();
    for i in 1..=5 {
        store.record(keyframe(i, ms(i * 100))).unwrap();
    }
    store.flush_journal().unwrap();
    store.close_journal().unwrap();
    assert!(!store.is_journalled());
    let names: Vec<String> = segments(dir.path())
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(!names.is_empty());
    assert!(
        names
            .iter()
            .all(|n| n.starts_with("wal-") && n.ends_with(".wal"))
    );
}

#[test]
fn recovers_keyframes_and_verifies_checksums() {
    let dir = TempDir::new("recover");
    let mut store = Store::new(10).unwrap();
    store.attach_journal(dir.path(), always()).unwrap();
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(ms(800), 0, SimEvent::tagged("FUTURE_TASK"));
    for i in 1..=4u64 {
        clock.advance_to(ms(i * 200)).unwrap();
        let mut parts = KeyframeParts::new(
            KeyframeId(i),
            ms(i * 200),
            i,
            clock.snapshot(),
            fel.snapshot(),
        );
        parts.custom_state = BTreeMap::from([("checkpoint".to_string(), i.to_string())]);
        store
            .record(SimulationKeyframe::create(parts).unwrap())
            .unwrap();
    }
    store.close_journal().unwrap();

    let (recovered, report) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(recovered.len(), 4);
    assert_eq!(report.records, 5, "open + 4 inserts");
    assert_eq!(report.torn_tail, None);
    let exact = recovered.keyframe(ms(600)).unwrap();
    assert_eq!(exact.sequence_number, 3);
    assert!(exact.is_valid_checksum());
    assert_eq!(exact.custom_state["checkpoint"], "3");
    assert_eq!(exact.fel.pending.len(), 1);
    assert_eq!(
        recovered.nearest_keyframe(ms(550)).unwrap().virtual_time,
        ms(400)
    );
    assert_eq!(recovered, store);
    assert!(!recovered.is_journalled());
}

/// Equal times (in and out of order), eviction of out-of-order keyframes, discard, clear, `issue_id` and the
/// capacity: the recovered store is the journalled one, not Swift's larger, unsorted one.
#[test]
fn recovery_rebuilds_the_same_store_not_a_larger_one() {
    let dir = TempDir::new("same");
    let mut store = Store::new(4).unwrap();
    store.issue_id();
    store
        .attach_journal(dir.path(), JournalOptions::default())
        .unwrap();
    for (id, t) in [(2, 300), (3, 100), (4, 300), (5, 200), (6, 200), (7, 50)] {
        store.record(keyframe(id, ms(t))).unwrap();
    }
    assert_eq!(ids(&store), vec![5, 6, 2, 4], "3 and 7 evicted");
    store.discard(ms(200));
    assert_eq!(ids(&store), vec![5, 6]);
    let issued = store.issue_id();
    store.record(keyframe(issued.get(), ms(150))).unwrap();
    store.try_discard(ms(1_000)).unwrap();
    store.flush_journal().unwrap();
    let (recovered, _) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(recovered, store);
    assert_eq!(recovered.max_keyframes(), 4);
    assert_eq!(ids(&recovered), vec![8, 5, 6]);

    store.try_clear().unwrap();
    store.flush_journal().unwrap();
    let (mut recovered, report) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(recovered, store);
    assert!(recovered.is_empty());
    assert_eq!(report.records, 11);
    assert_eq!(recovered.issue_id(), store.issue_id(), "same next id");
}

#[test]
fn reopen_and_continue() {
    let dir = TempDir::new("reopen");
    let options = JournalOptions {
        sync_policy: WALSyncPolicy::No,
        max_segment_bytes: 900,
    };
    let mut store = Store::new(6).unwrap();
    store.attach_journal(dir.path(), options).unwrap();
    for i in 1..=4 {
        store.record(keyframe(i, ms(i * 10))).unwrap();
    }
    store.close_journal().unwrap();

    let (mut reopened, first) = Store::reopen_journal(dir.path(), options).unwrap();
    assert_eq!(reopened, store);
    assert!(reopened.is_journalled());
    assert_eq!(reopened.journal_directory(), Some(dir.path()));
    for i in 5..=9 {
        let id = reopened.issue_id();
        assert_eq!(id, KeyframeId(i));
        reopened.record(keyframe(i, ms(i * 10))).unwrap();
        store.record(keyframe(i, ms(i * 10))).unwrap();
    }
    reopened.discard(ms(70));
    store.discard(ms(70));
    reopened.close_journal().unwrap();

    let (again, second) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(again, store);
    assert_eq!(second.records, first.records + 6);
    assert!(second.segments > 1, "small segments rotate");
}

#[test]
fn attach_errors_change_nothing() {
    let dir = TempDir::new("attach");
    assert_eq!(
        Store::recover_journal(dir.path()).unwrap_err(),
        JournalError::NoJournal(dir.path().to_path_buf())
    );

    let mut store = Store::new(3).unwrap();
    store.record(keyframe(1, ms(1))).unwrap();
    let mut bad = keyframe(2, ms(2));
    bad.sequence_number += 1;
    store.record(bad.clone()).unwrap(); // the in-memory store does not check (as Swift)
    assert_eq!(
        store.attach_journal(dir.path(), always()),
        Err(CheckpointError::Journal(JournalError::InvalidKeyframe(
            KeyframeId(2)
        )))
    );
    assert!(!store.is_journalled());
    store.discard(ms(1));
    store.attach_journal(dir.path(), always()).unwrap();
    assert_eq!(
        store.attach_journal(dir.path(), always()),
        Err(CheckpointError::Journal(JournalError::AlreadyAttached))
    );
    // A journalled store refuses a keyframe recovery would reject, and is unchanged.
    let before = store.clone();
    assert_eq!(
        store.record(bad),
        Err(CheckpointError::Journal(JournalError::InvalidKeyframe(
            KeyframeId(2)
        )))
    );
    assert_eq!(store, before);
    store.close_journal().unwrap();

    let mut other = Store::new(3).unwrap();
    assert_eq!(
        other.attach_journal(dir.path(), always()),
        Err(CheckpointError::Journal(JournalError::NotEmpty(
            dir.path().to_path_buf()
        )))
    );
    // The keyframes held at attach time are in the open record.
    let (recovered, report) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(recovered, store);
    assert_eq!(ids(&recovered), vec![1]);
    assert_eq!(report.records, 1);
}

/// A failed append changes nothing and poisons the journal; later changes report it; the directory recovers to
/// the changes before the failure.
#[test]
fn a_failed_write_poisons_the_journal() {
    let dir = TempDir::new("poison");
    let journal = dir.sub("journal");
    let options = JournalOptions {
        sync_policy: WALSyncPolicy::Always,
        max_segment_bytes: 64,
    };
    let mut store = Store::new(5).unwrap();
    store.attach_journal(&journal, options).unwrap();
    store.record(keyframe(1, ms(1))).unwrap();
    let saved = dir.sub("saved");
    std::fs::rename(&journal, &saved).unwrap();
    std::fs::write(&journal, b"not a directory").unwrap();
    let before = store.clone();
    let error = store.record(keyframe(2, ms(2))).unwrap_err();
    assert!(
        matches!(error, CheckpointError::Journal(JournalError::Io(_))),
        "{error}"
    );
    assert_eq!(store, before);
    assert!(store.journal_failure().is_some());
    assert!(matches!(
        store.record(keyframe(3, ms(3))),
        Err(CheckpointError::Journal(JournalError::Poisoned(_)))
    ));
    assert!(matches!(
        store.try_discard(ms(0)),
        Err(CheckpointError::Journal(JournalError::Poisoned(_)))
    ));
    assert_eq!(store, before);
    store.discard(ms(0));
    assert!(
        store.is_empty(),
        "discard cannot fail: applied, journal stays poisoned"
    );
    drop(store);
    let (recovered, _) = Store::recover_journal(&saved).unwrap();
    assert_eq!(recovered, before);
}

#[test]
fn clones_are_not_journalled_and_equality_ignores_the_journal() {
    let dir = TempDir::new("clone");
    let mut store = Store::new(2).unwrap();
    store.attach_journal(dir.path(), always()).unwrap();
    store.record(keyframe(1, ms(1))).unwrap();
    let mut copy = store.clone();
    assert!(!copy.is_journalled());
    assert_eq!(copy, store);
    copy.record(keyframe(2, ms(2))).unwrap();
    let (recovered, _) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(recovered, store);
    assert_ne!(recovered, copy);
    assert!(recovered.get(KeyframeId(1)).is_some());
}

/// Determinism: the same calls write the same journal, byte for byte (frames carry timestamp 0, not wall time).
#[test]
fn the_same_calls_write_the_same_bytes() {
    let dir = TempDir::new("determinism");
    for name in ["a", "b"] {
        let mut store = Store::new(3).unwrap();
        let options = JournalOptions {
            sync_policy: WALSyncPolicy::EverySecond,
            max_segment_bytes: 800,
        };
        store.attach_journal(dir.sub(name), options).unwrap();
        for (id, t) in [(1, 30), (2, 10), (3, 30), (4, 20), (5, 5)] {
            store.record(keyframe(id, ms(t))).unwrap();
        }
        store.discard(ms(20));
        store.close_journal().unwrap();
    }
    let a = segment_bytes(&dir.sub("a"));
    assert!(a.len() > 1);
    assert_eq!(a, segment_bytes(&dir.sub("b")));
}
