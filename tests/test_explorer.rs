// Copyright (c) 2026 the Sarita project authors

//! Schedule explorer: enumeration counts against closed forms, budgets, the stop check, random reproducibility
//! and option checks (the Swift reference's `ExplorerEnumerationGateTests` and `ExploringOracleTests` budgets).

use sarita_sim::{
    ChoiceError, ChoiceOracle, ChoicePoint, ExplorationStrategy, ExplorerError, ScenarioRun,
    ScheduleExplorer, StopReason, Xoshiro256StarStar,
};
use std::collections::{BTreeMap, BTreeSet};

type Run = Result<ScenarioRun<Vec<usize>>, ChoiceError>;

/// Eight independent yes/no(0.5) decisions `c0…c7`; no property can fail. The run's output is its vector.
fn eight(oracle: &mut dyn ChoiceOracle) -> Run {
    let point = |i: usize| ChoicePoint::custom(format!("c{i}"));
    let vector = (0..8)
        .map(|i| oracle.choose_bernoulli(&point(i), 0.5).map(usize::from))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ScenarioRun::passed(vector))
}

/// Explores `eight` and collects every run's vector in run order (the collector is test-only).
fn explore_eight(explorer: &ScheduleExplorer) -> (sarita_sim::ExplorationReport, Vec<Vec<usize>>) {
    let mut vectors = Vec::new();
    let mut scenario = |oracle: &mut dyn ChoiceOracle| {
        let run = eight(oracle)?;
        vectors.push(run.output.clone());
        Ok::<_, ChoiceError>(run)
    };
    let report = explorer.explore(&mut scenario).unwrap();
    (report, vectors)
}

/// The natural vector from the generator alone: choice `i` is `next_f64() < 0.5`.
fn natural_vector(seed: u64) -> Vec<usize> {
    let mut generator = Xoshiro256StarStar::new(seed);
    (0..8)
        .map(|_| usize::from(generator.next_f64() < 0.5))
        .collect()
}

fn all_vectors() -> BTreeSet<Vec<usize>> {
    (0..256usize)
        .map(|n| (0..8).map(|i| (n >> i) & 1).collect())
        .collect()
}

fn binomial(n: usize, k: usize) -> usize {
    (1..=k).fold(1, |acc, i| acc * (n - i + 1) / i)
}

fn distance(a: &[usize], b: &[usize]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[test]
fn exhaustive_runs_exactly_the_256_distinct_schedules() {
    let explorer = ScheduleExplorer::new(
        ExplorationStrategy::Exhaustive {
            max_choice_index: 8,
        },
        3,
    );
    let (report, vectors) = explore_eight(&explorer);
    assert!(report.completed && report.runs == 256 && vectors.len() == 256);
    assert_eq!(
        vectors.iter().cloned().collect::<BTreeSet<_>>(),
        all_vectors()
    );
    assert_eq!(report.coverage, "every schedule over the first 8 choices");
    for i in 0..8 {
        let site = ChoicePoint::custom(format!("c{i}"));
        assert_eq!(report.sites[&site], BTreeMap::from([(0, 128), (1, 128)]));
    }
}

#[test]
fn deviation_bounded_runs_the_binomial_sum_of_schedules_within_k_of_the_natural_run() {
    let natural = natural_vector(5);
    for k in 0..=8 {
        let strategy = ExplorationStrategy::DeviationBounded {
            max_deviations: k,
            max_choice_index: 500,
        };
        let (report, vectors) = explore_eight(&ScheduleExplorer::new(strategy, 5));
        let expected_count: usize = (0..=k).map(|i| binomial(8, i)).sum();
        let expected: BTreeSet<Vec<usize>> = all_vectors()
            .into_iter()
            .filter(|v| distance(v, &natural) <= k)
            .collect();
        assert!(
            report.completed && report.runs == expected_count && vectors.len() == expected_count,
            "k={k}"
        );
        assert_eq!(
            vectors.iter().cloned().collect::<BTreeSet<_>>(),
            expected,
            "k={k}"
        );
        let distances: Vec<usize> = vectors.iter().map(|v| distance(v, &natural)).collect();
        assert!(distances.is_sorted(), "fewer deviations first, k={k}");
    }
}

#[test]
fn exhaustive_and_deviation_bounded_agree_when_k_covers_every_choice() {
    let exhaustive = ScheduleExplorer::new(
        ExplorationStrategy::Exhaustive {
            max_choice_index: 8,
        },
        11,
    );
    let bounded = ScheduleExplorer::new(
        ExplorationStrategy::DeviationBounded {
            max_deviations: 8,
            max_choice_index: 8,
        },
        11,
    );
    let (a, va) = explore_eight(&exhaustive);
    let (b, vb) = explore_eight(&bounded);
    assert_eq!((va, a.runs, a.sites), (vb, b.runs, b.sites));
}

#[test]
fn max_choice_index_bounds_deviations_and_max_runs_cuts_deterministically() {
    let (report, vectors) = explore_eight(&ScheduleExplorer::new(
        ExplorationStrategy::Exhaustive {
            max_choice_index: 3,
        },
        5,
    ));
    assert!(report.completed && report.runs == 8);
    let natural = natural_vector(5);
    assert!(vectors.iter().all(|v| v[3..] == natural[3..]));

    let mut explorer = ScheduleExplorer::new(
        ExplorationStrategy::Exhaustive {
            max_choice_index: 8,
        },
        5,
    );
    explorer.max_runs = Some(100);
    let (cut, vectors) = explore_eight(&explorer);
    assert!(!cut.completed && cut.runs == 100 && vectors.len() == 100);
    assert_eq!(cut.stop, StopReason::MaxRuns(100));
    assert_eq!(
        cut.summary(),
        "every schedule over the first 8 choices, not complete: maxRuns 100 reached: not found within budget"
    );
    explorer.max_runs = Some(256);
    let (exact, _) = explore_eight(&explorer);
    assert!(
        exact.completed && exact.runs == 256,
        "a budget equal to the space does not cut it"
    );
    explorer.max_runs = Some(0);
    let (none, vectors) = explore_eight(&explorer);
    assert!(!none.completed && none.runs == 0 && vectors.is_empty());
}

#[test]
fn the_stop_check_ends_the_search_and_makes_it_incomplete() {
    let explorer = ScheduleExplorer::new(
        ExplorationStrategy::Exhaustive {
            max_choice_index: 8,
        },
        5,
    );
    let mut never = eight;
    let none = explorer.explore_until(&mut never, &mut |_| true).unwrap();
    assert!(!none.completed && none.runs == 0 && none.stop == StopReason::StopRequested);
    assert!(
        none.summary()
            .ends_with("not complete: stopped by the caller after 0 runs: not found within budget")
    );
    let five = explorer
        .explore_until(&mut never, &mut |p| p.runs >= 5)
        .unwrap();
    assert!(!five.completed && five.runs == 5);
}

#[test]
fn random_runs_are_reproducible_from_the_seed_and_never_complete() {
    let random = |seed| {
        let strategy = ExplorationStrategy::Random {
            runs: 20,
            flip_probability: 0.5,
            seeds: None,
        };
        explore_eight(&ScheduleExplorer::new(strategy, seed))
    };
    let (a, va) = random(9);
    let (b, vb) = random(9);
    assert_eq!((&a, &va), (&b, &vb));
    assert!(!a.completed && a.runs == 20 && a.stop == StopReason::Finished);
    let (_, other) = random(10);
    assert_ne!(va, other, "another seed gives other runs");

    let strategy = ExplorationStrategy::Random {
        runs: 6,
        flip_probability: 0.0,
        seeds: Some(vec![1, 2, 3]),
    };
    let (reseeded, vectors) = explore_eight(&ScheduleExplorer::new(strategy, 9));
    assert!(!reseeded.completed && reseeded.runs == 6);
    assert_eq!(
        reseeded.coverage,
        "6 random runs (flip probability 0, 3 seeds)"
    );
    let expected: Vec<Vec<usize>> = [1, 2, 3, 1, 2, 3].map(natural_vector).to_vec();
    assert_eq!(vectors, expected, "probability 0 is plain re-seeding");
}

#[test]
fn invalid_options_are_rejected() {
    for strategy in [
        ExplorationStrategy::Random {
            runs: 1,
            flip_probability: 1.5,
            seeds: None,
        },
        ExplorationStrategy::Random {
            runs: 1,
            flip_probability: f64::NAN,
            seeds: None,
        },
        ExplorationStrategy::Random {
            runs: 1,
            flip_probability: 0.5,
            seeds: Some(vec![]),
        },
    ] {
        let error = ScheduleExplorer::new(strategy, 1)
            .explore(&mut eight)
            .unwrap_err();
        assert!(
            matches!(error, ExplorerError::InvalidOptions(_)),
            "{error:?}"
        );
    }
}
