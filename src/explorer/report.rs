// Copyright (c) 2026 the Sarita project authors

//! What a search covered and found, and how it can fail.

use super::counterexample::Counterexample;
use crate::choice::{ChoiceError, ChoicePoint};
use std::collections::BTreeMap;
use thiserror::Error;

/// Why a search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// It ran every schedule of its strategy (for the random strategy: every run).
    Finished,
    /// It stopped at the first counterexample (`stop_at_first`), found in this schedule.
    Counterexample {
        /// The failing schedule's number.
        schedule: usize,
    },
    /// The run budget was used up with schedules left.
    MaxRuns(usize),
    /// The caller's stop check asked to stop with schedules left.
    StopRequested,
}

/// What a search covered and found. It is a function of the scenario and the explorer's settings, except where
/// the caller's stop check cut it (then `completed` is `false` and `stop` says so).
#[derive(Debug, Clone, PartialEq)]
pub struct ExplorationReport {
    /// `true` when the strategy's whole space was run: never for the random strategy, nor when a budget, the stop
    /// check or a counterexample with `stop_at_first` ended the search early.
    pub completed: bool,
    /// Why the search ended.
    pub stop: StopReason,
    /// The exact claim, e.g. "every schedule with ≤ 2 deviations at choice indices < 500".
    pub coverage: String,
    /// Search runs made (each a distinct schedule).
    pub runs: usize,
    /// Runs spent on minimisation.
    pub minimisation_runs: usize,
    /// The highest choice index any search run reached, or `None` if none made a choice.
    pub max_choice_index_seen: Option<usize>,
    /// How often each outcome was taken at each choice point, over the search runs.
    pub sites: BTreeMap<ChoicePoint, BTreeMap<usize, usize>>,
    /// Failing schedules, lowest-numbered first (at most one with `stop_at_first`), minimised if asked.
    pub counterexamples: Vec<Counterexample>,
}

impl ExplorationReport {
    /// One line: the coverage and what it found ("no violation", a counterexample, or "not found within budget").
    #[must_use]
    pub fn summary(&self) -> String {
        if let Some(first) = self.counterexamples.first() {
            let odds = first
                .likelihood()
                .map_or(String::new(), |l| format!(", likelihood {l}"));
            return format!(
                "{}: '{}' violated in schedule {} with {} deviation(s){odds}",
                self.coverage,
                first.failure.property,
                first.schedule,
                first.deviations.len()
            );
        }
        if self.completed {
            format!("{}: no violation", self.coverage)
        } else {
            format!("{}: not found within budget", self.coverage)
        }
    }
}

/// Errors of a search, a minimisation or a replay. `E` is the scenario's own error type.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ExplorerError<E> {
    /// A setting out of range.
    #[error("invalid exploration options: {0}")]
    InvalidOptions(String),
    /// A re-run did not repeat the decisions of the run it was derived from: the scenario depends on something
    /// besides its seed and choices (shared state between runs, wall time, other randomness). Not a counterexample.
    #[error("schedule {schedule} is not deterministic at choice {index}: {detail}")]
    Nondeterministic {
        /// The schedule's number.
        schedule: usize,
        /// The choice index where it diverged.
        index: usize,
        /// What differed.
        detail: String,
    },
    /// The oracle refused a decision (an invalid choice point, a replay that diverged from its log).
    #[error("schedule {schedule}: {error}")]
    Choice {
        /// The schedule's number.
        schedule: usize,
        /// The oracle's error.
        error: ChoiceError,
    },
    /// The scenario returned an error.
    #[error("schedule {schedule}: the scenario failed: {error}")]
    Scenario {
        /// The schedule's number.
        schedule: usize,
        /// The scenario's error.
        error: E,
    },
    /// A replayed counterexample did not fail the same way, or did not use its whole log.
    #[error("replay mismatch: expected {expected}, got {actual}")]
    ReplayMismatch {
        /// What the counterexample recorded.
        expected: String,
        /// What the replay did.
        actual: String,
    },
    /// A counterexample whose deviations do not match its own log.
    #[error("invalid counterexample: {0}")]
    InvalidCounterexample(String),
}
