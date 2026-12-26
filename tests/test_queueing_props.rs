// Copyright (c) 2026 the Sarita project authors

//! Property tests of `SimulationResource` over random request / release sequences, against a reference model that
//! is Swift's algorithm verbatim (a `Vec` wait queue with `insertIntoQueue`'s `firstIndex` insertion and
//! `removeFirst`). After every call: the same result, the same holders and queue order, consistent counts
//! (`requests = serviced + holders + queued`, holders ≤ capacity, a queue only when every server is busy), and the
//! sample-path Little's-law identities from the integrals:
//! `∫Q dt = total wait + Σ_queued (now − arrival)` and `∫S dt = total service + Σ_holders (now − start)`
//! (exact: whole-µs times, small integers). A JSON snapshot round trip restores an equal resource.
//!
//! Configuration: 400 cases, fixed seed (`RngSeed::Fixed`), no failure persistence.

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::{RequesterId, ResourceError, ResourceSnapshot, SimulationResource, VirtualTime};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
enum Op {
    /// Requester, priority, time step in µs.
    Request(u64, i64, u64),
    /// Index into the requesters 0..10 (holders, waiters or absent), time step in µs.
    Release(u64, u64),
    /// A request this many µs in the past.
    Backwards(u64),
    Metrics(u64),
    Snapshot,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (0u64..10, -1i64..2, 0u64..2_000).prop_map(|(r, p, dt)| Op::Request(r, p, dt)),
        4 => (0u64..10, 0u64..2_000).prop_map(|(r, dt)| Op::Release(r, dt)),
        1 => (1u64..1_000).prop_map(Op::Backwards),
        1 => (0u64..2_000).prop_map(Op::Metrics),
        1 => Just(Op::Snapshot),
    ]
}

/// Swift's `SimulationResource`, transcribed.
#[derive(Default)]
struct Model {
    holders: BTreeMap<u64, (u64, u64)>,
    queue: Vec<(u64, i64, u64)>,
}

impl Model {
    fn insert(&mut self, id: u64, priority: i64, arrival: u64) {
        let index = self
            .queue
            .iter()
            .position(|&(_, p, a)| {
                if p != priority {
                    p > priority
                } else {
                    a > arrival
                }
            })
            .unwrap_or(self.queue.len());
        self.queue.insert(index, (id, priority, arrival));
    }
}

fn us(t: u64) -> VirtualTime {
    VirtualTime::from_micros(t).unwrap()
}

fn check(capacity: usize, ops: &[Op]) -> Result<(), TestCaseError> {
    let mut resource = SimulationResource::new("r", capacity).unwrap();
    let mut model = Model::default();
    let mut now = 0u64;
    for op in ops {
        match *op {
            Op::Request(id, priority, dt) => {
                now += dt;
                let result = resource.request_with_priority(RequesterId(id), priority, us(now));
                let present =
                    model.holders.contains_key(&id) || model.queue.iter().any(|q| q.0 == id);
                if present {
                    prop_assert_eq!(result, Err(ResourceError::AlreadyPresent(RequesterId(id))));
                } else if model.holders.len() < capacity {
                    model.holders.insert(id, (now, now));
                    prop_assert_eq!(result, Ok(true));
                } else {
                    model.insert(id, priority, now);
                    prop_assert_eq!(result, Ok(false));
                }
            }
            Op::Release(id, dt) => {
                now += dt;
                let result = resource.release(RequesterId(id), us(now));
                if model.holders.remove(&id).is_none() {
                    prop_assert_eq!(result, Err(ResourceError::NotHolder(RequesterId(id))));
                } else if model.queue.is_empty() {
                    prop_assert_eq!(result, Ok(None));
                } else {
                    let (next, _, arrival) = model.queue.remove(0);
                    model.holders.insert(next, (now, arrival));
                    prop_assert_eq!(result, Ok(Some(RequesterId(next))));
                }
            }
            Op::Backwards(dt) => {
                if now >= dt {
                    let before = resource.clone();
                    let result = resource.request(RequesterId(0), us(now - dt));
                    let rejected = matches!(result, Err(ResourceError::NonMonotonicTime { .. }));
                    prop_assert!(rejected);
                    prop_assert_eq!(&resource, &before);
                }
            }
            Op::Metrics(dt) => now += dt,
            Op::Snapshot => {
                let json = serde_json::to_string(&resource.snapshot()).unwrap();
                let decoded: ResourceSnapshot = serde_json::from_str(&json).unwrap();
                let restored = SimulationResource::from_snapshot(&decoded).unwrap();
                prop_assert_eq!(&restored.snapshot(), &resource.snapshot());
            }
        }
        invariants(&mut resource, &model, capacity, now)?;
    }
    Ok(())
}

fn invariants(
    resource: &mut SimulationResource,
    model: &Model,
    capacity: usize,
    now: u64,
) -> Result<(), TestCaseError> {
    let holders: Vec<u64> = resource.holders().map(RequesterId::get).collect();
    let expected: Vec<u64> = model.holders.keys().copied().collect();
    prop_assert_eq!(holders, expected);
    let waiting: Vec<u64> = resource.waiting().map(RequesterId::get).collect();
    let expected: Vec<u64> = model.queue.iter().map(|q| q.0).collect();
    prop_assert_eq!(waiting, expected);
    prop_assert!(resource.active_count() <= capacity);
    prop_assert!(resource.queue_length() == 0 || resource.active_count() == capacity);
    let in_system = (resource.active_count() + resource.queue_length()) as u64;
    prop_assert_eq!(
        resource.total_requests(),
        resource.total_serviced() + in_system
    );

    let m = resource.metrics(us(now)).unwrap();
    let queued: u64 = model.queue.iter().map(|q| now - q.2).sum();
    let serving: u64 = model.holders.values().map(|h| now - h.0).sum();
    prop_assert_eq!(
        m.queue_time_integral_micros,
        (m.total_wait_time.as_micros() + queued) as f64
    );
    prop_assert_eq!(
        m.server_time_integral_micros,
        (m.total_service_time.as_micros() + serving) as f64
    );
    Ok(())
}

fn config() -> Config {
    Config {
        cases: 400,
        rng_seed: RngSeed::Fixed(0x5155_4555_4549_4E47),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn random_sequences_match_swift_and_keep_littles_identity(
        capacity in 1usize..4,
        ops in prop::collection::vec(op(), 0..80),
    ) {
        check(capacity, &ops)?;
    }
}
