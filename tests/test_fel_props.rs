// Copyright (c) 2026 the Sarita project authors

//! Property tests: `FutureEventList` against a naive reference model (a `Vec` sorted on every pop), over random
//! sequences of schedule, cancel (pending, popped, cancelled and unknown ids), peek, pop, pop_due, snapshot,
//! restore and clear. Results and `len` must agree after every call, and ids must never repeat.
//!
//! Configuration: 500 cases per property, fixed seed (`RngSeed::Fixed`), no failure persistence, so every run
//! explores the same cases.

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::{EventId, FutureEventList, FutureEventListSnapshot, VirtualTime};
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
enum Op {
    /// Time in ns (few values, some not whole µs, so ties and such times are common), priority, payload.
    Schedule(u64, i32, u16),
    /// Cancel the n-th id issued so far (pending, popped or cancelled), modulo their number.
    CancelIssued(usize),
    CancelUnknown(u64),
    Peek,
    Pop,
    PopDue(u64),
    Snapshot,
    Restore,
    Clear,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (prop::sample::select(vec![0u64, 1_000, 1_500, 2_000, 3_000]), -1i32..2, any::<u16>())
            .prop_map(|(t, p, v)| Op::Schedule(t, p, v)),
        3 => any::<usize>().prop_map(Op::CancelIssued),
        1 => (1u64 << 62..u64::MAX).prop_map(Op::CancelUnknown),
        2 => Just(Op::Peek),
        4 => Just(Op::Pop),
        2 => (0u64..4_000).prop_map(Op::PopDue),
        1 => Just(Op::Snapshot),
        1 => Just(Op::Restore),
        1 => Just(Op::Clear),
    ]
}

/// (id, time, priority, sequence, payload)
type Ev = (u64, u64, i32, u64, u16);

#[derive(Default)]
struct Model {
    items: Vec<Ev>,
    seq: u64,
    next_id: u64,
    saved: Option<(Vec<Ev>, u64, u64)>,
}

impl Model {
    fn sort(&mut self) {
        self.items.sort_by_key(|e| (e.1, e.2, e.3));
    }
    fn head(&mut self) -> Option<Ev> {
        self.sort();
        self.items.first().copied()
    }
    fn pop(&mut self) -> Option<Ev> {
        self.head()?;
        Some(self.items.remove(0))
    }
}

fn as_tuple(e: &sarita_sim::Scheduled<u16>) -> Ev {
    (
        e.id.get(),
        e.time.ticks(),
        e.priority,
        e.sequence,
        e.payload,
    )
}

fn check(ops: &[Op]) -> Result<(), TestCaseError> {
    let mut fel: FutureEventList<u16> = FutureEventList::new();
    let mut model = Model {
        next_id: 1,
        ..Model::default()
    };
    let mut saved: Option<FutureEventListSnapshot<u16>> = None;
    let mut issued: Vec<u64> = Vec::new();
    let mut seen = BTreeSet::new();
    for op in ops {
        match op {
            Op::Schedule(t, p, v) => {
                let id = fel.schedule(VirtualTime::from_ticks(*t), *p, *v);
                model.seq += 1;
                prop_assert_eq!(id.get(), model.next_id);
                model.items.push((model.next_id, *t, *p, model.seq, *v));
                model.next_id += 1;
                prop_assert!(seen.insert(id), "id {} issued twice", id);
                issued.push(id.get());
            }
            Op::CancelIssued(n) => {
                if issued.is_empty() {
                    continue;
                }
                let id = issued[n % issued.len()];
                let before = model.items.len();
                model.items.retain(|e| e.0 != id);
                prop_assert_eq!(
                    fel.cancel(EventId::from_raw(id)),
                    model.items.len() < before
                );
            }
            Op::CancelUnknown(raw) => prop_assert!(!fel.cancel(EventId::from_raw(*raw))),
            Op::Peek => prop_assert_eq!(fel.peek().map(as_tuple), model.head()),
            Op::Pop => prop_assert_eq!(fel.pop().map(|e| as_tuple(&e)), model.pop()),
            Op::PopDue(now) => {
                let due = model.head().filter(|e| e.1 <= *now);
                let expected = if due.is_some() { model.pop() } else { None };
                prop_assert_eq!(
                    fel.pop_due(VirtualTime::from_ticks(*now))
                        .map(|e| as_tuple(&e)),
                    expected
                );
            }
            Op::Snapshot => {
                saved = Some(fel.snapshot());
                model.sort();
                model.saved = Some((model.items.clone(), model.seq, model.next_id));
            }
            Op::Restore => {
                if let (Some(snapshot), Some((items, seq, next))) = (&saved, &model.saved) {
                    prop_assert!(fel.restore(snapshot).is_ok());
                    model.items = items.clone();
                    model.seq = *seq;
                    model.next_id = model.next_id.max(*next);
                }
            }
            Op::Clear => {
                fel.clear();
                model.items.clear();
                model.seq = 0;
            }
        }
        prop_assert_eq!(fel.len(), model.items.len());
        prop_assert_eq!(fel.is_empty(), model.items.is_empty());
        model.sort();
        let times: Vec<u64> = fel.pending_times().iter().map(|t| t.ticks()).collect();
        prop_assert_eq!(times, model.items.iter().map(|e| e.1).collect::<Vec<_>>());
    }
    Ok(())
}

fn config() -> Config {
    Config {
        cases: 500,
        rng_seed: RngSeed::Fixed(0x5EED_F00D),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_list_agrees_with_the_reference_model(ops in prop::collection::vec(op(), 0..120)) {
        check(&ops)?;
    }

    #[test]
    fn a_snapshot_restored_into_a_fresh_list_behaves_the_same(ops in prop::collection::vec(op(), 0..60)) {
        let mut fel: FutureEventList<u16> = FutureEventList::new();
        for op in &ops {
            if let Op::Schedule(t, p, v) = op {
                fel.schedule(VirtualTime::from_ticks(*t), *p, *v);
            } else if matches!(op, Op::Pop) {
                fel.pop();
            }
        }
        let snapshot = fel.snapshot();
        let mut copy = FutureEventList::new();
        prop_assert!(copy.restore(&snapshot).is_ok());
        prop_assert_eq!(copy.next_id(), fel.next_id());
        let a = fel.schedule(VirtualTime::ZERO, 0, 7);
        let b = copy.schedule(VirtualTime::ZERO, 0, 7);
        prop_assert_eq!(a, b);
        while let Some(x) = fel.pop() {
            prop_assert_eq!(Some(x), copy.pop());
        }
        prop_assert!(copy.is_empty());
    }
}
