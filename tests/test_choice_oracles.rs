// Copyright (c) 2026 the Sarita project authors

//! Swift `ChoiceOracleTests` (the oracles, the alignment rule) with Swift's inputs and assertions. The
//! smaller Rust-first checks are in `tests/test_choice.rs`; Swift's `TieBreakTests` are in `tests/test_fel_ties.rs`.
//!
//! | Swift test (ChoiceOracleTests) | Rust test |
//! | :--- | :--- |
//! | `bernoulliAlignment` | `bernoulli_alignment` |
//! | `positionalChoice` | `positional_choice` |
//! | `logCodingAndErrors` | `log_coding_and_errors` |
//! | `reposition` | `repositioning_truncates_a_recording` (test_choice) |
//! | `contextWithoutOracle` | n/a: a `HybridContext` always holds the run's oracle (`&mut dyn ChoiceOracle`), so there is no "no oracle" case; the plain generator is the natural-outcome oracle |
//! | `keyframeChoiceIndex` | `a_keyframe_choice_index_is_checksummed` |

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceLog, ChoiceOracle, ChoicePoint, ForcingOracle, FutureEventList,
    KeyframeId, KeyframeParts, RecordingOracle, ReplayOracle, RngSnapshot, SimEvent,
    SimulationClock, SimulationKeyframe, VirtualTime, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

/// Probabilities including the degenerate 0 and 1 (Swift's made-up test input).
const PROBABILITIES: [f64; 12] = [
    0.3, 0.0, 1.0, 0.9, 0.5, 0.0001, 1.0, 0.0, 0.7, 0.999_9, 0.25, 0.5,
];

type Driven = (Vec<(u64, u64, u64, u64)>, Vec<bool>);

/// Swift `reference(seed:)`: the pre-B1 drop test `p > 0 && nextDouble() < p`, written out.
fn reference(seed: u64) -> Driven {
    let mut g = Xoshiro256StarStar::new(seed);
    let (mut states, mut outcomes) = (Vec::new(), Vec::new());
    for p in PROBABILITIES {
        outcomes.push(p > 0.0 && g.next_f64() < p);
        states.push(g.state());
    }
    (states, outcomes)
}

/// Swift `drive(_:)`: the same decisions through an oracle, at sites `site<i>`.
fn drive(oracle: &mut dyn ChoiceOracle) -> Result<Driven, ChoiceError> {
    let (mut states, mut outcomes) = (Vec::new(), Vec::new());
    for (i, p) in PROBABILITIES.into_iter().enumerate() {
        outcomes.push(oracle.choose_bernoulli(&ChoicePoint::custom(format!("site{i}")), p)?);
        states.push(oracle.generator().state());
    }
    Ok((states, outcomes))
}

#[test]
fn bernoulli_alignment() -> Result<(), ChoiceError> {
    let reference = reference(99);
    let mut plain = Xoshiro256StarStar::new(99);
    assert_eq!(drive(&mut plain)?, reference);

    let mut recording = RecordingOracle::seeded(99);
    assert_eq!(drive(&mut recording)?, reference);
    let choices = PROBABILITIES
        .iter()
        .filter(|&&p| p > 0.0 && p < 1.0)
        .count();
    assert_eq!(recording.log().entries.len(), choices);
    assert_eq!(recording.log().seed, Some(99));

    let mut replay = ReplayOracle::new(recording.log().clone())?;
    assert_eq!(drive(&mut replay)?, reference);
    assert!(replay.is_complete());

    // Force every choice to the opposite outcome: same words, flipped decisions on the 0 < p < 1 points only.
    let flipped: Vec<usize> = recording.log().outcomes().iter().map(|o| 1 - o).collect();
    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(99), &flipped);
    let forced = drive(&mut forcing)?;
    assert_eq!(forced.0, reference.0);
    for (i, p) in PROBABILITIES.into_iter().enumerate() {
        let is_choice = p > 0.0 && p < 1.0;
        assert_eq!(
            forced.1[i],
            if is_choice {
                !reference.1[i]
            } else {
                reference.1[i]
            },
            "{i}"
        );
    }
    Ok(())
}

#[test]
fn positional_choice() -> Result<(), ChoiceError> {
    let mut g = Xoshiro256StarStar::new(5);
    let before = g.state();
    assert_eq!(g.choose(&ChoicePoint::custom_with_arity("x", 3), 2)?, 2);
    assert_eq!(g.state(), before);
    assert_eq!(
        g.choose(&ChoicePoint::custom_with_arity("x", 1), 0),
        Err(ChoiceError::InvalidArity(ChoicePoint::custom_with_arity(
            "x", 1
        )))
    );
    assert_eq!(
        g.choose(&ChoicePoint::custom_with_arity("x", 3), 3),
        Err(ChoiceError::OutcomeOutOfRange {
            index: None,
            point: ChoicePoint::custom_with_arity("x", 3),
            outcome: 3,
        })
    );
    let mut forcing = ForcingOracle::new(Xoshiro256StarStar::new(5), BTreeMap::from([(1, 7)]));
    assert_eq!(
        forcing.choose(&ChoicePoint::custom_with_arity("a", 3), 0)?,
        0
    );
    assert_eq!(
        forcing.choose(&ChoicePoint::custom_with_arity("b", 3), 0),
        Err(ChoiceError::OutcomeOutOfRange {
            index: Some(1),
            point: ChoicePoint::custom_with_arity("b", 3),
            outcome: 7,
        })
    );
    Ok(())
}

#[test]
fn log_coding_and_errors() -> Result<(), ChoiceError> {
    let tie = ChoicePoint::new(ChoiceKind::TieBreak, "t=5µs/p=0", 3);
    let mut recording = RecordingOracle::seeded(3);
    recording.choose_bernoulli(&ChoicePoint::custom("p"), 0.5)?;
    recording.choose(&tie, 0)?;
    let data = recording.log().encoded()?;
    assert_eq!(&ChoiceLog::decoded(&data)?, recording.log());
    assert_eq!(recording.log().encoded()?, data);

    let v2 = data.replace("\"version\":1", "\"version\":2");
    assert_ne!(v2, data);
    assert_eq!(
        ChoiceLog::decoded(&v2),
        Err(ChoiceError::UnsupportedLogVersion(2))
    );

    let mut replay = ReplayOracle::new(recording.log().clone())?;
    replay.choose_bernoulli(&ChoicePoint::custom("p"), 0.5)?;
    replay.choose(&tie, 0)?;
    assert_eq!(
        replay.choose(&ChoicePoint::custom("q"), 0),
        Err(ChoiceError::LogExhausted { index: 2 })
    );

    let zero = RngSnapshot {
        s0: 0,
        s1: 0,
        s2: 0,
        s3: 0,
    };
    let zero = ChoiceLog::new(None, zero);
    assert_eq!(
        ReplayOracle::new(zero).err(),
        Some(ChoiceError::InvalidInitialState)
    );
    Ok(())
}

#[test]
fn a_keyframe_choice_index_is_checksummed() {
    let parts = |choice_index| {
        let fel = FutureEventList::<SimEvent>::new().snapshot();
        let clock = SimulationClock::new().snapshot();
        let mut parts: KeyframeParts<SimEvent> =
            KeyframeParts::new(KeyframeId(1), VirtualTime::ZERO, 1, clock, fel);
        parts.choice_index = choice_index;
        parts
    };
    let plain = SimulationKeyframe::<SimEvent>::create(parts(None)).expect("plain");
    let indexed = SimulationKeyframe::<SimEvent>::create(parts(Some(4))).expect("indexed");
    assert_ne!(indexed.checksum, plain.checksum);
    let encoded = serde_json::to_string(&indexed).expect("encode");
    let tampered = encoded.replace("\"choice_index\":4", "\"choice_index\":3");
    assert_ne!(tampered, encoded);
    let tampered: SimulationKeyframe<SimEvent> = serde_json::from_str(&tampered).expect("decode");
    assert_eq!(tampered.choice_index, Some(3));
    assert!(!tampered.is_valid_checksum());
}
