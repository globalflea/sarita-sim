// Copyright (c) 2026 the Sarita project authors

//! Property tests of the checkpoint journal: random sequences of record (new and reused ids, so duplicates,
//! equal times and out-of-order times), discard, clear and `issue_id` on a journalled store with small segments,
//! next to an unjournalled model store given the same calls. Recovery from every prefix of the journal's records
//! equals the model after the call that wrote that record; the last segment cut at a random byte recovers to some
//! prefix and reports a tear exactly when the cut is inside a frame.
//!
//! Configuration: 128 cases per property, fixed seed (`RngSeed::Fixed`), no failure persistence.

#![cfg(feature = "journal")]

mod journal_support;

use journal_support::{
    Store, TempDir, copy_all, copy_prefix, cut_last, frames, keyframe, segments,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::checkpoint::{JournalError, JournalOptions};
use sarita_sim::{VirtualTime, WALSyncPolicy};
use std::path::Path;

#[derive(Debug, Clone)]
enum Op {
    /// A new id from `issue_id`, at this time (µs).
    Record(u64),
    /// Re-record the n-th id issued so far (a duplicate if it is still held), at this time (µs).
    Rerecord(usize, u64),
    Discard(u64),
    Clear,
    IssueId,
}

fn time() -> impl Strategy<Value = u64> {
    prop::sample::select(vec![0u64, 10, 20, 20, 30, 40, 55])
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => time().prop_map(Op::Record),
        2 => (any::<usize>(), time()).prop_map(|(n, t)| Op::Rerecord(n, t)),
        2 => time().prop_map(Op::Discard),
        1 => Just(Op::Clear),
        1 => Just(Op::IssueId),
    ]
}

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).unwrap()
}

/// Runs `ops` on a journalled store in `dir` and a model; returns the model after each record written.
fn run(dir: &Path, capacity: usize, ops: &[Op]) -> Vec<Store> {
    let options = JournalOptions {
        sync_policy: WALSyncPolicy::No,
        max_segment_bytes: 1_200,
    };
    let mut store = Store::new(capacity).unwrap();
    let mut model = Store::new(capacity).unwrap();
    store.attach_journal(dir, options).unwrap();
    let mut states = vec![model.clone()];
    let mut issued = Vec::new();
    for op in ops {
        let wrote = match *op {
            Op::Record(t) | Op::Rerecord(_, t) => {
                let id = match *op {
                    Op::Rerecord(n, _) if !issued.is_empty() => issued[n % issued.len()],
                    _ => {
                        let id = store.issue_id();
                        assert_eq!(model.issue_id(), id);
                        issued.push(id);
                        id
                    }
                };
                let a = store.record(keyframe(id.get(), us(t)));
                let b = model.record(keyframe(id.get(), us(t)));
                assert_eq!(a, b);
                a.is_ok()
            }
            Op::Discard(t) => {
                store.try_discard(us(t)).unwrap();
                model.discard(us(t));
                true
            }
            Op::Clear => {
                store.try_clear().unwrap();
                model.clear();
                true
            }
            Op::IssueId => {
                assert_eq!(store.issue_id(), model.issue_id());
                false
            }
        };
        assert_eq!(store, model);
        // `issue_id` alone and a refused duplicate write nothing (the next record carries the next id), so the
        // model is kept at each record written.
        if wrote {
            states.push(model.clone());
        }
    }
    store.close_journal().unwrap();
    states
}

fn config() -> Config {
    Config {
        cases: 128,
        rng_seed: RngSeed::Fixed(0x10A2_7A1C),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn every_prefix_recovers_the_model_at_that_point(
        capacity in 1usize..6,
        ops in prop::collection::vec(op(), 0..24),
    ) {
        let dir = TempDir::new("prop-prefix");
        let journal = dir.sub("journal");
        let states = run(&journal, capacity, &ops);
        let records = frames(&journal).len();
        prop_assert_eq!(records, states.len());
        let empty = dir.sub("empty");
        copy_prefix(&journal, &empty, 0);
        prop_assert_eq!(Store::recover_journal(&empty).unwrap_err(), JournalError::NoJournal(empty.clone()));
        for k in 1..=records {
            let prefix = dir.sub(&format!("prefix-{k}"));
            copy_prefix(&journal, &prefix, k);
            let (recovered, report) = Store::recover_journal(&prefix).unwrap();
            prop_assert_eq!(&recovered, &states[k - 1], "prefix {}", k);
            prop_assert_eq!(report.records, k);
            prop_assert_eq!(report.torn_tail, None);
        }
    }

    #[test]
    fn a_cut_last_segment_recovers_a_prefix_and_reports_the_tear(
        capacity in 1usize..6,
        ops in prop::collection::vec(op(), 1..24),
        cut in any::<prop::sample::Index>(),
    ) {
        let dir = TempDir::new("prop-cut");
        let journal = dir.sub("journal");
        let states = run(&journal, capacity, &ops);
        let all = frames(&journal);
        let last = segments(&journal).pop().unwrap();
        let length = std::fs::metadata(&last).unwrap().len();
        let at = cut.index(usize::try_from(length).unwrap() + 1) as u64;
        let copy = dir.sub("cut");
        copy_all(&journal, &copy);
        cut_last(&copy, at);
        let last_name = last.file_name().unwrap();
        let in_last: Vec<(u64, u64)> =
            all.iter().filter(|f| f.0 == last).map(|f| (f.1, f.2)).collect();
        let kept = all.len() - in_last.iter().filter(|(o, s)| o + s > at).count();
        let on_boundary = at == 0 || in_last.iter().any(|(o, s)| o + s == at) || in_last.is_empty();
        match Store::recover_journal(&copy) {
            Ok((recovered, report)) => {
                prop_assert_eq!(report.records, kept);
                prop_assert_eq!(&recovered, &states[kept - 1]);
                match report.torn_tail {
                    Some(tear) => {
                        prop_assert!(!on_boundary);
                        prop_assert_eq!(tear.segment, copy.join(last_name));
                        prop_assert_eq!(tear.record_index, kept);
                        prop_assert_eq!(tear.sequence_number, kept as u64 + 1);
                        prop_assert_eq!(tear.offset + tear.dropped_bytes, at);
                    }
                    None => prop_assert!(on_boundary, "cut at {} inside a frame, no tear", at),
                }
            }
            Err(error) => {
                prop_assert_eq!(kept, 0, "{}", error);
                prop_assert_eq!(error, JournalError::NoJournal(copy.clone()));
            }
        }
    }
}
