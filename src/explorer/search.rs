// Copyright (c) 2026 the Sarita project authors

//! The search: schedules numbered in the order they run, results taken in that order.

use super::counterexample::{Counterexample, Deviation, ExploredChoice};
use super::options::{ExplorationStrategy, ScheduleExplorer};
use super::oracle::ExploringOracle;
use super::report::{ExplorationReport, ExplorerError, StopReason};
use super::run::{RunRecord, execute};
use super::scenario::{Progress, Scenario};
use crate::choice::ChoicePoint;
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::BTreeMap;

/// Mixed into the explorer's seed to seed the random strategy's flip seeds (the Swift reference's constant).
const FLIP_SEED_MIX: u64 = 0x9E37_79B9_7F4A_7C15;

/// One schedule of a deviation-bounded or exhaustive search.
struct Job {
    number: usize,
    deviations: Vec<Deviation>,
    /// Index of the parent's record in the previous level's `parents`.
    parent: Option<usize>,
}

/// A search in progress.
pub(crate) struct Search<'a, S: Scenario> {
    explorer: &'a ScheduleExplorer,
    scenario: &'a mut S,
    should_stop: &'a mut dyn FnMut(&Progress) -> bool,
    pub(crate) runs: usize,
    max_choice_index_seen: Option<usize>,
    sites: BTreeMap<ChoicePoint, BTreeMap<usize, usize>>,
    pub(crate) counterexamples: Vec<Counterexample>,
    stop: StopReason,
}

impl<'a, S: Scenario> Search<'a, S> {
    pub(crate) fn new(
        explorer: &'a ScheduleExplorer,
        scenario: &'a mut S,
        should_stop: &'a mut dyn FnMut(&Progress) -> bool,
    ) -> Self {
        Self {
            explorer,
            scenario,
            should_stop,
            runs: 0,
            max_choice_index_seen: None,
            sites: BTreeMap::new(),
            counterexamples: Vec::new(),
            stop: StopReason::Finished,
        }
    }

    /// The scenario and the stop check, for minimisation after the search.
    pub(crate) fn parts(&mut self) -> (&mut S, &mut (dyn FnMut(&Progress) -> bool + 'a)) {
        (&mut *self.scenario, &mut *self.should_stop)
    }

    /// Runs the strategy's schedules until it is done or something stops it.
    pub(crate) fn run(&mut self) -> Result<(), ExplorerError<S::Error>> {
        match &self.explorer.strategy {
            ExplorationStrategy::DeviationBounded {
                max_deviations,
                max_choice_index,
            } => self.deepen(*max_deviations, *max_choice_index),
            ExplorationStrategy::Exhaustive { max_choice_index } => {
                self.deepen(usize::MAX, *max_choice_index)
            }
            ExplorationStrategy::Random {
                runs,
                flip_probability,
                seeds,
            } => self.random(*runs, *flip_probability, seeds.as_deref()),
        }
    }

    /// The report, with `counterexamples` (possibly minimised) and the minimisation runs spent on them.
    pub(crate) fn report(
        self,
        counterexamples: Vec<Counterexample>,
        minimisation_runs: usize,
    ) -> ExplorationReport {
        let random = matches!(self.explorer.strategy, ExplorationStrategy::Random { .. });
        let pruned = !random && !self.explorer.stop_at_first && !counterexamples.is_empty();
        ExplorationReport {
            completed: self.stop == StopReason::Finished && !random,
            coverage: self.explorer.coverage(&self.stop, self.runs, pruned),
            stop: self.stop,
            runs: self.runs,
            minimisation_runs,
            max_choice_index_seen: self.max_choice_index_seen,
            sites: self.sites,
            counterexamples,
        }
    }

    /// Whether a budget forbids another run; records why.
    fn out_of_budget(&mut self) -> bool {
        if let Some(max) = self.explorer.max_runs.filter(|max| self.runs >= *max) {
            self.stop = StopReason::MaxRuns(max);
            return true;
        }
        let progress = Progress {
            runs: self.runs,
            minimisation_runs: 0,
        };
        if (self.should_stop)(&progress) {
            self.stop = StopReason::StopRequested;
            return true;
        }
        false
    }

    /// Runs one schedule, with the stop check asked between the slices of a long run; `None` (and the stop
    /// recorded) when it stopped the run.
    fn execute(
        &mut self,
        oracle: ExploringOracle,
        seed: u64,
        schedule: usize,
    ) -> Result<Option<RunRecord<S::Output>>, ExplorerError<S::Error>> {
        let progress = Progress {
            runs: self.runs,
            minimisation_runs: 0,
        };
        let should_stop = &mut *self.should_stop;
        let mut interrupt = || should_stop(&progress);
        let record = execute(&mut *self.scenario, oracle, seed, schedule, &mut interrupt)?;
        if record.is_none() {
            self.stop = StopReason::StopRequested;
        }
        Ok(record)
    }

    /// Counts a run; returns `true` when the search must stop at its failure.
    fn take<O>(&mut self, schedule: usize, record: &RunRecord<O>) -> bool {
        self.runs += 1;
        let last = record.choices.len().checked_sub(1);
        self.max_choice_index_seen = self.max_choice_index_seen.max(last);
        for choice in &record.choices {
            *self
                .sites
                .entry(choice.point.clone())
                .or_default()
                .entry(choice.outcome)
                .or_insert(0) += 1;
        }
        let Some(counterexample) = record.counterexample(schedule) else {
            return false;
        };
        self.counterexamples.push(counterexample);
        if self.explorer.stop_at_first {
            self.stop = StopReason::Counterexample { schedule };
        }
        self.explorer.stop_at_first
    }

    /// Iterative deepening: level `d` holds every schedule with `d` deviations, made from level `d − 1`'s records
    /// in number order (a child deviates after its parent's last deviation, at an index below `n`, to each outcome
    /// other than the natural one). Failing schedules get no children. Children numbered at or past `max_runs`
    /// are never made, so a budget also bounds memory.
    fn deepen(&mut self, k: usize, n: usize) -> Result<(), ExplorerError<S::Error>> {
        let seed = self.explorer.seed;
        let mut level = vec![Job {
            number: 0,
            deviations: Vec::new(),
            parent: None,
        }];
        let mut parents: Vec<Vec<ExploredChoice>> = Vec::new();
        let mut next_number = 1;
        let mut cut_by_budget = false;
        while !level.is_empty() {
            let mut children = Vec::new();
            let mut next_parents = Vec::new();
            for job in level {
                if self.out_of_budget() {
                    return Ok(());
                }
                let expected = match (job.parent, job.deviations.last()) {
                    (Some(parent), Some(last)) => parents
                        .get(parent)
                        .and_then(|choices| choices.get(..=last.index))
                        .map(<[ExploredChoice]>::to_vec)
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let deviations = job
                    .deviations
                    .iter()
                    .map(|d| (d.index, d.clone()))
                    .collect();
                let oracle = ExploringOracle::scheduled_unchecked(seed, deviations, expected);
                let Some(record) = self.execute(oracle, seed, job.number)? else {
                    return Ok(());
                };
                if self.take(job.number, &record) {
                    return Ok(());
                }
                if record.failure.is_some() || job.deviations.len() >= k {
                    continue;
                }
                let first = job.deviations.last().map_or(0, |d| d.index + 1);
                let parent = next_parents.len();
                let before = children.len();
                'choices: for (index, choice) in
                    record.choices.iter().enumerate().take(n).skip(first)
                {
                    if !self.explorer.may_deviate(choice.point.kind) {
                        continue;
                    }
                    for outcome in (0..choice.point.arity).filter(|o| *o != choice.natural) {
                        if self.explorer.max_runs.is_some_and(|max| next_number >= max) {
                            cut_by_budget = true;
                            break 'choices;
                        }
                        let mut deviations = job.deviations.clone();
                        deviations.push(Deviation {
                            index,
                            point: choice.point.clone(),
                            outcome,
                            natural: choice.natural,
                            probability: choice.probability,
                        });
                        children.push(Job {
                            number: next_number,
                            deviations,
                            parent: Some(parent),
                        });
                        next_number += 1;
                    }
                }
                if children.len() > before {
                    next_parents.push(record.choices);
                }
            }
            level = children;
            parents = next_parents;
        }
        if cut_by_budget {
            self.stop = StopReason::MaxRuns(self.explorer.max_runs.unwrap_or(next_number));
        }
        Ok(())
    }

    /// `runs` random runs; run `r` uses the `r`-th flip seed and model seed `seeds[r % len]`.
    fn random(
        &mut self,
        runs: usize,
        probability: f64,
        seeds: Option<&[u64]>,
    ) -> Result<(), ExplorerError<S::Error>> {
        let mut flip_seeds = Xoshiro256StarStar::new(self.explorer.seed ^ FLIP_SEED_MIX);
        for number in 0..runs {
            if self.out_of_budget() {
                return Ok(());
            }
            let seed = seeds
                .and_then(|s| s.get(number.checked_rem(s.len())?))
                .copied()
                .unwrap_or(self.explorer.seed);
            let kinds = self.explorer.deviation_kinds.clone();
            let oracle = ExploringOracle::random(seed, flip_seeds.next_u64(), probability, kinds);
            let Some(record) = self.execute(oracle, seed, number)? else {
                return Ok(());
            };
            if self.take(number, &record) {
                return Ok(());
            }
        }
        Ok(())
    }
}
