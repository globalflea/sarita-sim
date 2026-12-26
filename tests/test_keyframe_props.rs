// Copyright (c) 2026 the Sarita project authors

//! Property test: the keyframe checksum detects any single changed field. The base keyframe has a non-empty event
//! list, a resource with a holder and a waiter, a generator, custom state, a choice index and a hybrid state (a
//! test type with an exact double); each case changes one field (or one part of a nested field) to another value
//! and checks that the checksum no longer matches, and that the JSON round trip keeps the keyframe valid.
//!
//! Configuration: 600 cases, fixed seed (`RngSeed::Fixed`), no failure persistence.

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::{
    EventId, FutureEventList, KeyframeId, KeyframeParts, RequesterId, RngSnapshot, SimEvent,
    SimulationClock, SimulationKeyframe, SimulationResource, VirtualTime, Xoshiro256StarStar,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Hybrid {
    #[serde(with = "sarita_sim::exact")]
    x: f64,
    mode: u8,
}

type Keyframe = SimulationKeyframe<SimEvent, Hybrid>;

fn base() -> Keyframe {
    let mut clock = SimulationClock::with_max_duration(VirtualTime::from_secs(60).unwrap());
    clock
        .advance_to(VirtualTime::from_millis(5).unwrap())
        .unwrap();
    let mut fel = FutureEventList::new();
    fel.schedule(
        VirtualTime::from_millis(7).unwrap(),
        0,
        SimEvent::new("A", "first"),
    );
    fel.schedule(
        VirtualTime::from_millis(9).unwrap(),
        1,
        SimEvent::tagged("B"),
    );
    let mut resource = SimulationResource::new("CPU_0", 1).unwrap();
    resource
        .request(RequesterId(1), VirtualTime::from_millis(1).unwrap())
        .unwrap();
    resource
        .request(RequesterId(2), VirtualTime::from_millis(2).unwrap())
        .unwrap();
    resource
        .metrics(VirtualTime::from_millis(5).unwrap())
        .unwrap();
    let mut parts = KeyframeParts::new(
        KeyframeId(3),
        clock.now(),
        4,
        clock.snapshot(),
        fel.snapshot(),
    );
    parts.resources.insert("CPU_0".into(), resource.snapshot());
    parts.rng = Some(RngSnapshot::of(&Xoshiro256StarStar::new(42)));
    parts.custom_state.insert("phase".into(), "WARMUP".into());
    parts.custom_state.insert("zone".into(), "A1".into());
    parts.choice_index = Some(2);
    parts.hybrid = Some(Hybrid {
        x: 0.1 + 0.2,
        mode: 1,
    });
    Keyframe::create(parts).unwrap()
}

/// Changes field `field` of `k`, using `v` (never zero) to pick the new value.
fn mutate(k: &mut Keyframe, field: u8, v: u64) {
    let res = k.resources.get_mut("CPU_0").unwrap();
    match field {
        0 => k.id = KeyframeId(k.id.0 ^ v),
        1 => k.virtual_time = VirtualTime::from_ticks(k.virtual_time.ticks() ^ v),
        2 => k.sequence_number ^= v,
        3 => k.clock.time = VirtualTime::from_ticks(k.clock.time.ticks() ^ v),
        4 => k.clock.paused = !k.clock.paused,
        5 => k.clock.max_duration = None,
        6 => k.fel.pending[0].time = VirtualTime::from_ticks(k.fel.pending[0].time.ticks() ^ v),
        7 => k.fel.pending[1].priority ^= (v as i32) | 1,
        8 => k.fel.pending[0].sequence ^= v,
        9 => k.fel.pending[1].id = EventId::from_raw(k.fel.pending[1].id.get() ^ v),
        10 => k.fel.pending[0].payload.tag.push('x'),
        11 => k.fel.pending[0].payload.description = format!("{v}"),
        12 => {
            k.fel.pending.pop();
        }
        13 => k.fel.sequence_counter ^= v,
        14 => k.fel.next_id ^= v,
        15 => res.queue_time_integral_micros = flip(res.queue_time_integral_micros, v),
        16 => res.server_time_integral_micros = flip(res.server_time_integral_micros, v),
        17 => res.total_requests ^= v,
        18 => res.total_serviced ^= v,
        19 => res.active_holders[0].requester = RequesterId(res.active_holders[0].requester.0 ^ v),
        20 => res.wait_queue[0].priority ^= v as i64,
        21 => res.last_update_time = VirtualTime::from_ticks(res.last_update_time.ticks() ^ v),
        22 => res.total_wait_time = VirtualTime::from_ticks(res.total_wait_time.ticks() ^ v),
        23 => res.capacity ^= v as usize,
        24 => {
            let mut rng = k.rng.unwrap_or(RngSnapshot {
                s0: 1,
                s1: 2,
                s2: 3,
                s3: 4,
            });
            rng.s2 ^= v;
            k.rng = Some(rng);
        }
        25 => k.rng = None,
        26 => {
            k.custom_state.insert("phase".into(), format!("P{v}"));
        }
        27 => {
            k.custom_state.insert(format!("k{v}"), String::new());
        }
        28 => k.choice_index = Some(k.choice_index.unwrap_or(0) ^ v),
        29 => k.choice_index = None,
        30 => {
            let hybrid = k.hybrid.as_mut().unwrap();
            hybrid.x = flip(hybrid.x, v);
        }
        31 => k.hybrid = None,
        _ => {
            let renamed = k.resources.remove("CPU_0").unwrap();
            k.resources.insert(format!("CPU_{v}"), renamed);
        }
    }
}

/// Flips one bit of `x`'s pattern (bit `v % 64`).
fn flip(x: f64, v: u64) -> f64 {
    f64::from_bits(x.to_bits() ^ (1u64 << (v % 64)))
}

fn config() -> Config {
    Config {
        cases: 600,
        rng_seed: RngSeed::Fixed(0x4B45_5946_5241_4D45),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn any_single_changed_field_breaks_the_checksum(field in 0u8..33, v in 1u64..u64::from(u32::MAX)) {
        let original = base();
        prop_assert!(original.is_valid_checksum());
        let mut changed = original.clone();
        mutate(&mut changed, field, v);
        prop_assert_ne!(
            changed.canonical_bytes().unwrap(),
            original.canonical_bytes().unwrap()
        );
        prop_assert!(!changed.is_valid_checksum(), "field {} with {} kept the checksum", field, v);

        let json = serde_json::to_string(&changed).unwrap();
        let decoded: Keyframe = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(decoded.canonical_bytes().unwrap(), changed.canonical_bytes().unwrap());
        let resealed = Keyframe::create(KeyframeParts {
            id: decoded.id,
            virtual_time: decoded.virtual_time,
            sequence_number: decoded.sequence_number,
            clock: decoded.clock,
            fel: decoded.fel,
            resources: decoded.resources,
            rng: decoded.rng,
            custom_state: decoded.custom_state,
            choice_index: decoded.choice_index,
            hybrid: decoded.hybrid,
        })
        .unwrap();
        prop_assert!(resealed.is_valid_checksum());
    }
}

#[test]
fn a_seeded_capture_is_deterministic() {
    assert_eq!(
        serde_json::to_string(&base()).unwrap(),
        serde_json::to_string(&base()).unwrap()
    );
}
