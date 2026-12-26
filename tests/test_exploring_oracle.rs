// Copyright (c) 2026 the Sarita project authors

//! The exploring oracle: alignment, the checks on forced deviations, keyed and random modes, replay, and
//! minimisation of a counterexample the natural run already explains (the Swift reference's `ExploringOracleTests`
//! plus regressions for the Swift defects the port fixes).
//!
//! | Swift test (ExploringOracleTests) | Rust test |
//! | :--- | :--- |
//! | `alignment` | `forcing_a_decision_changes_no_draw_and_natural_outcomes_and_p_are_recorded` |
//! | `prefixChecks` | `prefix_checks` (through the explorer: the expected-prefix constructor is crate-internal), `a_deviation_at_another_point_or_never_reached_is_divergence` |
//! | `keyed` | `keyed_mode_forces_by_point_and_occurrence_whatever_comes_between` |
//! | `random` | `random_mode_flips_from_its_own_generator_and_cannot_reposition` |
//! | `budgets` | `the_stop_check_ends_the_search_and_makes_it_incomplete`, `random_runs_are_reproducible_from_the_seed_and_never_complete`, `invalid_options_are_rejected` (test_explorer; a caller's stop check replaces the time limit, there are no workers) |

use sarita_sim::{
    ChoiceError, ChoiceOracle, ChoicePoint, Deviation, ExplorationStrategy, ExplorerError,
    ExploringOracle, Failure, ScenarioRun, ScheduleExplorer, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

/// Four yes/no(0.3) decisions with a plain draw after each: the decisions and the draws.
fn drive(oracle: &mut dyn ChoiceOracle) -> (Vec<bool>, Vec<u64>) {
    let mut outcomes = Vec::new();
    let mut draws = Vec::new();
    for i in 0..4 {
        outcomes.push(
            oracle
                .choose_bernoulli(&ChoicePoint::custom(format!("c{i}")), 0.3)
                .unwrap(),
        );
        draws.push(oracle.generator().next_u64());
    }
    (outcomes, draws)
}

fn deviation(index: usize, outcome: usize, natural: usize) -> Deviation {
    let point = ChoicePoint::custom(format!("c{index}"));
    Deviation {
        index,
        point,
        outcome,
        natural,
        probability: Some(0.3),
    }
}

#[test]
fn forcing_a_decision_changes_no_draw_and_natural_outcomes_and_p_are_recorded() {
    // Reference from the generator alone: each decision is one next_f64() < 0.3, then one draw.
    let mut generator = Xoshiro256StarStar::new(9);
    let mut natural = Vec::new();
    let mut draws = Vec::new();
    for _ in 0..4 {
        natural.push(generator.next_f64() < 0.3);
        draws.push(generator.next_u64());
    }
    let mut plain = ExploringOracle::natural(9);
    assert_eq!(drive(&mut plain), (natural.clone(), draws.clone()));
    assert!(plain.taken_deviations().is_empty());

    let flipped = deviation(1, usize::from(!natural[1]), usize::from(natural[1]));
    let mut forced = ExploringOracle::with_deviations(9, vec![flipped.clone()]).unwrap();
    let (outcomes, forced_draws) = drive(&mut forced);
    assert_eq!(forced_draws, draws);
    let expected: Vec<bool> = natural
        .iter()
        .enumerate()
        .map(|(i, n)| if i == 1 { !n } else { *n })
        .collect();
    assert_eq!(outcomes, expected);
    assert_eq!(forced.taken_deviations(), [flipped]);
    assert!(forced.choices().iter().all(|c| c.probability == Some(0.3)));
    assert_eq!(*forced.generator(), generator);
    assert_eq!(forced.unreached_deviation(), None);
}

#[test]
fn deviations_that_cannot_be_applied_are_rejected_not_dropped_or_clamped() {
    let duplicate = vec![deviation(1, 1, 0), deviation(1, 0, 1)];
    let not_a_deviation = vec![deviation(2, 1, 1)];
    let out_of_range = vec![deviation(0, 2, 0)];
    for deviations in [duplicate, not_a_deviation] {
        let error = ExploringOracle::with_deviations(1, deviations).unwrap_err();
        assert!(
            matches!(error, ChoiceError::InvalidDeviation { .. }),
            "{error:?}"
        );
    }
    let error = ExploringOracle::with_deviations(1, out_of_range).unwrap_err();
    assert!(
        matches!(error, ChoiceError::OutcomeOutOfRange { outcome: 2, .. }),
        "{error:?}"
    );
}

#[test]
fn a_deviation_at_another_point_or_never_reached_is_divergence() {
    let mut other = ExploringOracle::with_deviations(1, vec![deviation(1, 1, 0)]).unwrap();
    other.choose(&ChoicePoint::custom("c0"), 0).unwrap();
    let error = other
        .choose(&ChoicePoint::custom("elsewhere"), 0)
        .unwrap_err();
    assert!(
        matches!(error, ChoiceError::ScheduleDiverged { index: 1, .. }),
        "{error:?}"
    );
    assert_eq!(
        other.fault(),
        Some(&error),
        "kept even if the scenario swallows it"
    );

    let mut short = ExploringOracle::with_deviations(1, vec![deviation(3, 1, 0)]).unwrap();
    short.choose(&ChoicePoint::custom("c0"), 0).unwrap();
    assert_eq!(short.unreached_deviation(), Some(3));
}

#[test]
fn keyed_mode_forces_by_point_and_occurrence_whatever_comes_between() {
    let (a, b) = (ChoicePoint::custom("a"), ChoicePoint::custom("b"));
    let mut oracle = ExploringOracle::keyed(1, BTreeMap::from([((a.clone(), 1), 1)]));
    assert_eq!(oracle.choose(&a, 0), Ok(0));
    assert_eq!(oracle.choose(&b, 0), Ok(0));
    assert_eq!(oracle.choose(&b, 0), Ok(0));
    assert_eq!(oracle.choose(&a, 0), Ok(1));
    let indices: Vec<usize> = oracle.taken_deviations().iter().map(|d| d.index).collect();
    assert_eq!(indices, [3]);

    let mut out_of_range = ExploringOracle::keyed(1, BTreeMap::from([((a.clone(), 0), 5)]));
    let error = out_of_range.choose(&a, 0).unwrap_err();
    assert!(
        matches!(error, ChoiceError::OutcomeOutOfRange { outcome: 5, .. }),
        "{error:?}"
    );
}

#[test]
fn random_mode_flips_from_its_own_generator_and_cannot_reposition() {
    let reference = drive(&mut ExploringOracle::natural(4));
    let mut always = ExploringOracle::random(4, 99, 1.0, None);
    let (outcomes, draws) = drive(&mut always);
    assert_eq!(draws, reference.1, "the model's draws are unchanged");
    let flipped: Vec<bool> = reference.0.iter().map(|o| !o).collect();
    assert_eq!(
        outcomes, flipped,
        "probability 1, two outcomes: always the other one"
    );
    let half = || drive(&mut ExploringOracle::random(4, 99, 0.5, None));
    assert_eq!(half(), half());
    assert_eq!(
        always.reposition(0),
        Err(ChoiceError::RepositionUnsupported)
    );
}

#[test]
fn a_replay_records_natural_outcomes_and_reproduces_the_deviations() {
    let flipped = deviation(2, 1, 0);
    let natural = drive(&mut ExploringOracle::natural(21)).0;
    let flipped = if natural[2] {
        deviation(2, 0, 1)
    } else {
        flipped
    };
    let mut forced = ExploringOracle::with_deviations(21, vec![flipped.clone()]).unwrap();
    let run = drive(&mut forced);
    let mut replay = ExploringOracle::replaying(forced.log()).unwrap();
    assert_eq!(drive(&mut replay), run);
    assert!(replay.replay_is_complete());
    assert_eq!(replay.taken_deviations(), [flipped]);
}

#[test]
fn a_one_deviation_counterexample_the_natural_run_explains_shrinks_to_none() {
    // One decision, and the run fails whatever it decides: a random flip gives a 1-deviation counterexample.
    let mut always_fails = |oracle: &mut dyn ChoiceOracle| {
        oracle.choose_bernoulli(&ChoicePoint::custom("x"), 0.5)?;
        Ok::<_, ChoiceError>(ScenarioRun::failed(
            (),
            Failure::new("never", "always fails"),
        ))
    };
    let strategy = ExplorationStrategy::Random {
        runs: 1,
        flip_probability: 1.0,
        seeds: None,
    };
    let mut explorer = ScheduleExplorer::new(strategy, 3);
    explorer.minimise = false;
    let raw = explorer.explore(&mut always_fails).unwrap();
    assert_eq!(raw.counterexamples[0].deviations.len(), 1);
    explorer.minimise = true;
    let report = explorer.explore(&mut always_fails).unwrap();
    let cx = &report.counterexamples[0];
    assert!(cx.deviations.is_empty() && cx.minimal);
    assert_eq!((report.minimisation_runs, cx.likelihood()), (1, Some(1.0)));
}

/// Swift `ExploringOracleTests.prefixChecks` through the explorer (the expected-prefix constructor is internal in
/// Rust): a child run must repeat its parent's choices before the deviation, and must reach the deviation. Two
/// choices `a` (natural 0) and `b` (natural 1); schedule 2 deviates at choice 1, and on that run the scenario
/// changes `mode`.
fn prefix_scenario(
    mode: &'static str,
) -> impl FnMut(&mut dyn ChoiceOracle) -> Result<ScenarioRun<()>, ChoiceError> {
    let (a, b) = (ChoicePoint::custom("a"), ChoicePoint::custom("b"));
    let mut calls = 0;
    move |oracle: &mut dyn ChoiceOracle| {
        calls += 1;
        let child = calls == 3;
        match mode {
            "other" if child => {
                oracle.choose(&b, 0)?;
            }
            "short" if child => {
                oracle.choose(&a, 0)?;
            }
            _ => {
                oracle.choose(&a, 0)?;
                oracle.choose(&b, 1)?;
            }
        }
        Ok(ScenarioRun::passed(()))
    }
}

#[test]
fn prefix_checks() {
    let explorer = || {
        let strategy = ExplorationStrategy::DeviationBounded {
            max_deviations: 1,
            max_choice_index: 10,
        };
        ScheduleExplorer::new(strategy, 1)
    };
    let report = explorer().explore(&mut prefix_scenario("same")).unwrap();
    assert_eq!(report.runs, 3);

    let error = explorer()
        .explore(&mut prefix_scenario("other"))
        .unwrap_err();
    assert!(
        matches!(&error, ExplorerError::Nondeterministic { schedule: 2, index: 0, detail }
            if detail.contains("expected Custom 'a'") && detail.contains("got Custom 'b'")),
        "{error:?}"
    );

    let error = explorer()
        .explore(&mut prefix_scenario("short"))
        .unwrap_err();
    assert_eq!(
        error,
        ExplorerError::Nondeterministic {
            schedule: 2,
            index: 1,
            detail: "the run made 1 choices; the parent run reached choice 1".to_owned(),
        }
    );
}
