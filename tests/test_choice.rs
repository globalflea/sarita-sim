// Copyright (c) 2026 the Sarita project authors

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceLog, ChoiceOracle, ChoicePoint, ForcingOracle, RecordingOracle,
    ReplayOracle, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

fn drop_point(site: &str) -> ChoicePoint {
    ChoicePoint::new(ChoiceKind::MeshDrop, site, 2)
}

/// A small "run": three yes/no decisions with plain draws in between, then a tie-break.
fn run(oracle: &mut dyn ChoiceOracle) -> Result<(Vec<bool>, Vec<u64>, usize), ChoiceError> {
    let mut decisions = Vec::new();
    let mut draws = Vec::new();
    for site in ["a->b", "b->c", "c->a"] {
        decisions.push(oracle.choose_bernoulli(&drop_point(site), 0.5)?);
        draws.push(oracle.generator().next_u64());
    }
    let tie = oracle.choose(&ChoicePoint::new(ChoiceKind::TieBreak, "t=10", 3), 0)?;
    Ok((decisions, draws, tie))
}

#[test]
fn plain_generator_takes_natural_outcomes_and_does_not_count() {
    let mut rng = Xoshiro256StarStar::new(7);
    assert_eq!(rng.choice_index(), None);
    assert_eq!(
        rng.choose(&ChoicePoint::new(ChoiceKind::TieBreak, "t", 3), 2),
        Ok(2)
    );
    assert!(matches!(
        rng.choose(&ChoicePoint::new(ChoiceKind::TieBreak, "t", 3), 3),
        Err(ChoiceError::OutcomeOutOfRange { outcome: 3, .. })
    ));
    assert!(matches!(
        rng.choose(&ChoicePoint::new(ChoiceKind::Custom, "one", 1), 0),
        Err(ChoiceError::InvalidArity(_))
    ));
}

#[test]
fn certain_and_impossible_decisions_are_not_choice_points() {
    let mut oracle = RecordingOracle::seeded(1);
    let before = oracle.generator().clone();
    assert_eq!(oracle.choose_bernoulli(&drop_point("x"), 0.0), Ok(false));
    assert_eq!(
        oracle.choose_bernoulli(&drop_point("x"), f64::NAN),
        Ok(false)
    );
    assert_eq!(*oracle.generator(), before, "probability 0 draws nothing");
    assert_eq!(oracle.choose_bernoulli(&drop_point("x"), 1.0), Ok(true));
    assert_ne!(
        *oracle.generator(),
        before,
        "probability 1 draws once, like any probability above 0"
    );
    assert!(oracle.log().entries.is_empty());
}

#[test]
fn a_recorded_run_replays_with_the_same_decisions_and_draws() {
    let mut recording = RecordingOracle::seeded(42);
    let original = run(&mut recording).expect("run");
    let log = recording.into_log();
    assert_eq!(log.entries.len(), 4);
    assert_eq!(log.seed, Some(42));

    let mut replay = ReplayOracle::new(log.clone()).expect("replay");
    assert_eq!(run(&mut replay).expect("replayed run"), original);
    assert!(replay.is_complete());

    // Twice from the same seed: the same log.
    let mut again = RecordingOracle::seeded(42);
    run(&mut again).expect("run");
    assert_eq!(again.into_log(), log);
}

#[test]
fn forcing_a_decision_does_not_shift_later_draws() {
    let mut natural = RecordingOracle::seeded(42);
    let (decisions, draws, _) = run(&mut natural).expect("run");

    let forced = BTreeMap::from([(0, usize::from(!decisions[0])), (3, 2)]);
    let mut steered = RecordingOracle::new(
        ForcingOracle::new(Xoshiro256StarStar::new(42), forced),
        Some(42),
    );
    let (steered_decisions, steered_draws, tie) = run(&mut steered).expect("steered run");

    assert_eq!(steered_decisions[0], !decisions[0]);
    assert_eq!(
        &steered_decisions[1..],
        &decisions[1..],
        "unforced decisions are unchanged"
    );
    assert_eq!(steered_draws, draws, "every plain draw is unchanged");
    assert_eq!(tie, 2);
    assert_eq!(
        steered.log().outcomes()[3],
        2,
        "the recording logs the outcome actually taken"
    );
}

#[test]
fn a_replay_reports_divergence_and_exhaustion() {
    let mut recording = RecordingOracle::seeded(3);
    recording
        .choose_bernoulli(&drop_point("a->b"), 0.5)
        .expect("choice");
    let log = recording.into_log();

    let mut replay = ReplayOracle::new(log.clone()).expect("replay");
    assert!(matches!(
        replay.choose_bernoulli(&drop_point("other"), 0.5),
        Err(ChoiceError::ReplayDiverged { index: 0, .. })
    ));

    let mut replay = ReplayOracle::new(log).expect("replay");
    replay
        .choose_bernoulli(&drop_point("a->b"), 0.5)
        .expect("first choice");
    assert_eq!(
        replay.choose_bernoulli(&drop_point("a->b"), 0.5),
        Err(ChoiceError::LogExhausted { index: 1 })
    );
}

#[test]
fn a_forced_outcome_out_of_range_is_an_error_not_a_panic() {
    let mut oracle = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[5]);
    assert!(matches!(
        oracle.choose(&ChoicePoint::new(ChoiceKind::TieBreak, "t", 2), 0),
        Err(ChoiceError::OutcomeOutOfRange {
            index: Some(0),
            outcome: 5,
            ..
        })
    ));
}

#[test]
fn repositioning_truncates_a_recording() {
    let mut oracle = RecordingOracle::seeded(9);
    run(&mut oracle).expect("run");
    oracle.reposition(2).expect("reposition");
    assert_eq!(oracle.choice_index(), Some(2));
    assert_eq!(
        oracle.reposition(3),
        Err(ChoiceError::RepositionOutOfRange {
            index: 3,
            available: 2
        })
    );
}

#[test]
fn the_log_round_trips_as_sorted_json_in_the_shared_format() {
    let mut oracle = RecordingOracle::seeded(42);
    oracle
        .choose_bernoulli(&drop_point("a->b"), 0.5)
        .expect("choice");
    let log = oracle.into_log();
    let text = log.encoded().expect("encode");
    assert!(
        text.starts_with(r#"{"entries":[{"outcome":"#),
        "sorted keys: {text}"
    );
    assert!(
        text.contains(r#""point":{"arity":2,"kind":"meshDrop","site":"a->b"}"#),
        "{text}"
    );
    assert!(
        text.contains(r#""initialState":{"s0":"#)
            && text.contains(r#""seed":42"#)
            && text.contains(r#""version":1"#)
    );
    assert_eq!(ChoiceLog::decoded(&text).expect("decode"), log);

    let newer = text.replace(r#""version":1"#, r#""version":2"#);
    assert_eq!(
        ChoiceLog::decoded(&newer),
        Err(ChoiceError::UnsupportedLogVersion(2))
    );
    let zeroed =
        r#"{"entries":[],"initialState":{"s0":0,"s1":0,"s2":0,"s3":0},"seed":null,"version":1}"#;
    let log = ChoiceLog::decoded(zeroed).expect("decode");
    assert!(matches!(
        ReplayOracle::new(log),
        Err(ChoiceError::InvalidInitialState)
    ));
}
