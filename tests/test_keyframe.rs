// Copyright (c) 2026 the Sarita project authors

//! `SimulationKeyframe`: the Swift reference's keyframe tests (the parts that need no `TimelineScrubber`), the
//! exact JSON round trip and the canonical encoding.
//!
//! | Swift test (file)                                                     | Rust test / status                          |
//! | :-------------------------------------------------------------------- | :------------------------------------------ |
//! | `testKeyframeChecksumAndTamper` (CheckpointAndScrubbingTests)         | `keyframe_checksum_and_tamper`              |
//! | `testCheckpointStoreLookupAndEviction` (CheckpointAndScrubbingTests)  | `tests/test_checkpoint_store.rs`            |
//! | `testScrubberRewindAndReplay` (CheckpointAndScrubbingTests)           | `tests/test_scrubber.rs`                    |
//! | `testScrubberCorruptedKeyframeRejection` (CheckpointAndScrubbingTests) | checksum part: `a_wrong_checksum_is_detected`; the `ScrubError`: `tests/test_scrubber.rs` |
//! | `nonFiniteValuesSurviveKeyframing` ×5 (CheckpointHardeningTests)      | `non_finite_values_survive_keyframing` (with the clock's speed multiplier, as in Swift; capture by scrubber: `tests/test_scrubber_exact.rs`) |
//! | `scrubFromPausedKeyframe` (CheckpointHardeningTests)                  | `tests/test_scrubber.rs`                    |
//! | `scrubWhileUserPaused` (CheckpointHardeningTests)                     | `tests/test_scrubber.rs`                    |
//! | `rngRestoredForReplay` (CheckpointHardeningTests)                     | restore part: `keyframe_rng_restores_the_generator`; the scrub: `tests/test_scrubber.rs` |
//! | `zeroRNGSnapshotRejected` (CheckpointHardeningTests)                  | keyframe part: `a_zero_rng_snapshot_yields_no_generator`; the restore error: `tests/test_scrubber.rs` |
//! | `coordinatorInitAndConfiguration` (SimulationScrubberTests)           | UI (`tests/test_scrubber.rs`)               |
//! | `coordinatorPlayPauseAndStepping` (SimulationScrubberTests)           | UI                                          |
//! | `scrubberViewInstantiation` (SimulationScrubberTests)                 | UI                                          |

use sarita_sim::exact::same_bits;
use sarita_sim::{
    CheckpointStore, FutureEventList, KeyframeId, KeyframeParts, RngSnapshot, SimEvent,
    SimulationClock, SimulationClockMode, SimulationKeyframe, SimulationResource, VirtualTime,
    Xoshiro256StarStar,
};

type Keyframe = SimulationKeyframe<SimEvent>;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

fn empty_parts(id: u64, at: VirtualTime) -> KeyframeParts<SimEvent> {
    let mut clock = SimulationClock::new();
    clock.advance_to(at).unwrap();
    let fel = FutureEventList::<SimEvent>::new();
    KeyframeParts::new(KeyframeId(id), at, id, clock.snapshot(), fel.snapshot())
}

#[test]
fn keyframe_checksum_and_tamper() {
    let mut clock = SimulationClock::new();
    clock.advance_to(ms(500)).unwrap();
    let mut fel = FutureEventList::new();
    fel.schedule(ms(600), 0, SimEvent::tagged("EVENT_A"));
    let mut parts = KeyframeParts::new(KeyframeId(1), ms(500), 1, clock.snapshot(), fel.snapshot());
    parts.custom_state.insert("phase".into(), "WARMUP".into());
    let kf = Keyframe::create(parts).unwrap();

    assert!(kf.is_valid_checksum());
    assert_eq!(kf.virtual_time, ms(500));
    assert_eq!(kf.sequence_number, 1);
    assert_eq!(kf.custom_state["phase"], "WARMUP");

    let mut tampered = kf.clone();
    tampered
        .custom_state
        .insert("phase".into(), "TAMPERED".into());
    assert!(!tampered.is_valid_checksum());
}

#[test]
fn a_wrong_checksum_is_detected() {
    let mut bad = Keyframe::create(empty_parts(1, ms(100))).unwrap();
    bad.checksum = 99_999;
    assert!(!bad.is_valid_checksum());
}

/// Swift's awkward values (NaN, ±∞, the smallest subnormal, 0.1 + 0.2), plus −0.0 and a NaN with a payload, in
/// a resource's integrals: the keyframe is created, recorded, verified, and round-trips through JSON bit-exactly.
#[test]
fn non_finite_values_survive_keyframing() {
    let values = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(1),
        0.1 + 0.2,
        -0.0,
        f64::from_bits(0xFFF0_0000_0000_0001),
    ];
    for value in values {
        let mut resource = SimulationResource::new("CPU_0", 1).unwrap();
        let mut snap = resource.snapshot();
        snap.queue_time_integral_micros = value;
        snap.server_time_integral_micros = -value;
        resource.restore(&snap).unwrap();

        let mut parts = empty_parts(1, VirtualTime::ZERO);
        let clock = SimulationClock::configured(
            VirtualTime::ZERO,
            SimulationClockMode::EventDriven,
            value,
            None,
        );
        parts.clock = clock.snapshot();
        parts.resources.insert("CPU_0".into(), resource.snapshot());
        let keyframe = Keyframe::create(parts).unwrap();
        assert!(keyframe.is_valid_checksum());
        let mut store = CheckpointStore::new(10).unwrap();
        store.record(keyframe.clone()).unwrap();
        assert_eq!(store.len(), 1);

        let json = serde_json::to_string(&keyframe).unwrap();
        let decoded: Keyframe = serde_json::from_str(&json).unwrap();
        assert!(decoded.is_valid_checksum());
        assert_eq!(decoded.checksum, keyframe.checksum);
        assert_eq!(
            decoded.canonical_bytes().unwrap(),
            keyframe.canonical_bytes().unwrap()
        );
        assert!(same_bits(decoded.clock.speed_multiplier, value));
        let res = &decoded.resources["CPU_0"];
        assert!(same_bits(res.queue_time_integral_micros, value));
        assert!(same_bits(res.server_time_integral_micros, -value));
    }
}

/// A payload-carrying NaN and a NaN without one, 0.0 and −0.0: different bit patterns give different checksums.
#[test]
fn the_checksum_tells_bit_patterns_apart() {
    let pairs = [
        (f64::NAN, f64::from_bits(0x7FF8_0000_0000_0001)),
        (0.0, -0.0),
        (f64::INFINITY, f64::NAN),
    ];
    for (a, b) in pairs {
        let checksum = |value: f64| {
            let mut resource = SimulationResource::new("r", 1).unwrap();
            let mut snap = resource.snapshot();
            snap.queue_time_integral_micros = value;
            resource.restore(&snap).unwrap();
            let mut parts = empty_parts(1, VirtualTime::ZERO);
            parts.resources.insert("r".into(), resource.snapshot());
            Keyframe::create(parts).unwrap().checksum
        };
        assert_ne!(checksum(a), checksum(b));
    }
}

#[test]
fn keyframe_rng_restores_the_generator() {
    let mut rng = Xoshiro256StarStar::new(42);
    let mut parts = empty_parts(1, VirtualTime::ZERO);
    parts.rng = Some(RngSnapshot::of(&rng));
    let keyframe = Keyframe::create(parts).unwrap();
    let original: Vec<u64> = (0..3).map(|_| rng.next_u64()).collect();

    let json = serde_json::to_string(&keyframe).unwrap();
    let decoded: Keyframe = serde_json::from_str(&json).unwrap();
    let mut restored = decoded.rng.unwrap().generator().unwrap();
    let replayed: Vec<u64> = (0..3).map(|_| restored.next_u64()).collect();
    assert_eq!(replayed, original);
}

#[test]
fn a_zero_rng_snapshot_yields_no_generator() {
    let mut parts = empty_parts(1, VirtualTime::ZERO);
    parts.rng = Some(RngSnapshot {
        s0: 0,
        s1: 0,
        s2: 0,
        s3: 0,
    });
    let keyframe = Keyframe::create(parts).unwrap();
    assert!(keyframe.is_valid_checksum());
    assert!(keyframe.rng.unwrap().generator().is_err());
}

/// The canonical encoding is compact JSON in the documented field order.
#[test]
fn the_canonical_encoding_is_documented_json() {
    let mut parts = empty_parts(7, ms(1));
    parts.custom_state.insert("b".into(), "2".into());
    parts.custom_state.insert("a".into(), "1".into());
    parts.choice_index = Some(3);
    let keyframe = Keyframe::create(parts).unwrap();
    let text = String::from_utf8(keyframe.canonical_bytes().unwrap()).unwrap();
    assert_eq!(
        text,
        concat!(
            r#"{"id":7,"virtual_time":{"ticks":1000000},"sequence_number":7,"#,
            r#""clock":{"time":{"ticks":1000000},"paused":false,"max_duration":null},"#,
            r#""fel":{"pending":[],"sequence_counter":0,"next_id":1},"resources":{},"rng":null,"#,
            r#""custom_state":{"a":"1","b":"2"},"choice_index":3,"hybrid":null}"#
        )
    );
    assert_eq!(
        keyframe.checksum,
        sarita_core::hashing::Adler32::checksum(text.as_bytes())
    );
}
