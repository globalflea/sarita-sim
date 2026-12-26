// Copyright (c) 2026 the Sarita project authors

//! How to explore: the strategy, the budgets, and what to do with counterexamples.

use super::report::{ExplorerError, StopReason};
use crate::choice::ChoiceKind;
use std::collections::BTreeSet;

/// Which schedules to run.
#[derive(Debug, Clone, PartialEq)]
pub enum ExplorationStrategy {
    /// Iterative deepening on the number of deviations: the natural run, then every schedule with 1 deviation,
    /// then 2, … up to `max_deviations`, each deviation at a choice index below `max_choice_index`. A schedule's
    /// children deviate only after its last deviation, so no schedule runs twice, and the first counterexample has
    /// the fewest deviations.
    DeviationBounded {
        /// The most deviations a schedule may have.
        max_deviations: usize,
        /// Deviations go only at choice indexes below this.
        max_choice_index: usize,
    },
    /// Every outcome at every choice index below `max_choice_index` (deviations unbounded), fewest deviations
    /// first. The number of schedules grows exponentially: bound it with `max_runs`.
    Exhaustive {
        /// Deviations go only at choice indexes below this.
        max_choice_index: usize,
    },
    /// `runs` runs in which each choice takes, with `flip_probability`, a uniformly chosen other outcome. The
    /// flips are seeded from the explorer's seed, so the run list is reproducible. With `seeds`, run `r` uses
    /// model seed `seeds[r % seeds.len()]` (with probability 0 that is plain re-seeding). Never complete.
    Random {
        /// How many runs.
        runs: usize,
        /// The chance that a choice deviates, in `[0, 1]`.
        flip_probability: f64,
        /// Model seeds to cycle through instead of the explorer's seed.
        seeds: Option<Vec<u64>>,
    },
}

/// Explores a [`super::Scenario`]'s decisions. Every run starts afresh and is a function of the seed and the
/// forced decisions, so the report is a function of the scenario and these settings alone.
///
/// There is no wall-clock time limit inside the kernel: pass a stop check to
/// [`ScheduleExplorer::explore_until`] instead (for example `|_| Instant::now() >= deadline`, written by the
/// caller). A search it stops reports `completed: false` and [`StopReason::StopRequested`].
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleExplorer {
    /// Which schedules to run.
    pub strategy: ExplorationStrategy,
    /// The seed of the model's generator (the random strategy's `seeds` replace it per run).
    pub seed: u64,
    /// The most search runs; schedules numbered from this on are not run, and the report says so.
    pub max_runs: Option<usize>,
    /// Stop at the first counterexample (the default); otherwise collect every failing schedule.
    pub stop_at_first: bool,
    /// Shrink each counterexample by delta debugging (the default).
    pub minimise: bool,
    /// Deviate only at choice points of these kinds (all kinds when `None`); other choices keep their natural
    /// outcome in every schedule.
    pub deviation_kinds: Option<BTreeSet<ChoiceKind>>,
}

impl ScheduleExplorer {
    /// An explorer with `strategy` and `seed`, no run budget, stopping at the first counterexample and minimising it.
    #[must_use]
    pub fn new(strategy: ExplorationStrategy, seed: u64) -> Self {
        Self {
            strategy,
            seed,
            max_runs: None,
            stop_at_first: true,
            minimise: true,
            deviation_kinds: None,
        }
    }

    /// Whether choice points of `kind` may deviate.
    pub(crate) fn may_deviate(&self, kind: ChoiceKind) -> bool {
        self.deviation_kinds
            .as_ref()
            .is_none_or(|kinds| kinds.contains(&kind))
    }

    /// Checks the settings: a flip probability in `[0, 1]`, a non-empty seed list, a non-empty kind filter.
    pub(crate) fn validate<E>(&self) -> Result<(), ExplorerError<E>> {
        let invalid = |detail: &str| Err(ExplorerError::InvalidOptions(detail.to_owned()));
        if let ExplorationStrategy::Random {
            flip_probability,
            seeds,
            ..
        } = &self.strategy
        {
            if !(0.0..=1.0).contains(flip_probability) {
                return invalid("the flip probability must be in [0, 1]");
            }
            if seeds.as_ref().is_some_and(Vec::is_empty) {
                return invalid("the seed list must not be empty");
            }
        }
        if self
            .deviation_kinds
            .as_ref()
            .is_some_and(BTreeSet::is_empty)
        {
            return invalid("the deviation kinds must not be empty");
        }
        Ok(())
    }

    /// The exact claim a search with these settings makes, and why it stopped, in one line.
    pub(crate) fn coverage(&self, stop: &StopReason, runs: usize, pruned: bool) -> String {
        let mut text = match &self.strategy {
            ExplorationStrategy::DeviationBounded {
                max_deviations,
                max_choice_index,
            } => format!(
                "every schedule with ≤ {max_deviations} deviation{} at choice indices < {max_choice_index}",
                if *max_deviations == 1 { "" } else { "s" }
            ),
            ExplorationStrategy::Exhaustive { max_choice_index } => {
                format!("every schedule over the first {max_choice_index} choices")
            }
            ExplorationStrategy::Random {
                runs,
                flip_probability,
                seeds,
            } => {
                let seeds = seeds
                    .as_ref()
                    .map_or(String::new(), |s| format!(", {} seeds", s.len()));
                format!("{runs} random runs (flip probability {flip_probability}{seeds})")
            }
        };
        if let Some(kinds) = &self.deviation_kinds {
            text.push_str(&format!(", deviating only at {kinds:?}"));
        }
        if pruned {
            text.push_str(", extensions of failing schedules not run");
        }
        match stop {
            StopReason::Finished => {}
            StopReason::Counterexample { schedule } => text.push_str(&format!(
                ", stopped at the first counterexample (schedule {schedule})"
            )),
            StopReason::MaxRuns(max) => {
                text.push_str(&format!(", not complete: maxRuns {max} reached"));
            }
            StopReason::StopRequested => text.push_str(&format!(
                ", not complete: stopped by the caller after {runs} runs"
            )),
        }
        text
    }
}
