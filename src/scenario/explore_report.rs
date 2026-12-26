// Copyright (c) 2026 the Sarita project authors

//! The report of an explored scenario as JSON (schema 1): what was covered, why it stopped (`cancelled` when the
//! caller's check stopped it), how often each outcome was taken, and the counterexamples, each with its deviations
//! and the choice log that replays it (`sarita_sim_hybrid_create_replay`).

use super::SCENARIO_SCHEMA;
use super::error::ScenarioError;
use super::num::Num;
use crate::choice::ChoicePoint;
use crate::choice_log::ChoiceLog;
use crate::explorer::{Counterexample, Deviation, ExplorationReport, ExplorerError, StopReason};
use serde::{Deserialize, Serialize};
use std::fmt::Display;

/// Why the search ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum StopJson {
    /// Every schedule of the strategy ran.
    Finished,
    /// The first counterexample ended it (`stop_at_first`).
    Counterexample {
        /// The failing schedule's number.
        schedule: usize,
    },
    /// The run budget was used up.
    MaxRuns {
        /// The budget.
        max_runs: usize,
    },
    /// The cancel token (or the caller's stop check) stopped it.
    Cancelled,
}

/// How often each outcome was taken at one choice point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiteJson {
    /// The choice point.
    pub point: ChoicePoint,
    /// `[outcome, count]` pairs, by outcome.
    pub outcomes: Vec<(usize, usize)>,
}

/// A counterexample.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CounterexampleJson {
    /// The schedule's number in search order.
    pub schedule: usize,
    /// The model seed of the failing run.
    pub seed: u64,
    /// Whether minimisation finished on it.
    pub minimal: bool,
    /// The violated property.
    pub property: String,
    /// When it was violated (the witness's time), in ns.
    pub time_ns: Option<u64>,
    /// Why.
    pub description: String,
    /// The product of the deviated outcomes' probabilities (`null` with a positional deviation).
    pub likelihood: Option<Num>,
    /// The deviations from the natural outcomes, in index order.
    pub deviations: Vec<Deviation>,
    /// The choice log that replays it: give this object to `sarita_sim_hybrid_create_replay`.
    pub choice_log: ChoiceLog,
}

impl From<&Counterexample> for CounterexampleJson {
    fn from(cx: &Counterexample) -> Self {
        Self {
            schedule: cx.schedule,
            seed: cx.seed,
            minimal: cx.minimal,
            property: cx.failure.property.clone(),
            time_ns: cx.failure.time.map(|t| t.ticks()),
            description: cx.failure.description.clone(),
            likelihood: cx.likelihood().map(Num),
            deviations: cx.deviations.clone(),
            choice_log: cx.log.clone(),
        }
    }
}

/// The report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExploreReport {
    /// Schema of the report.
    pub schema: u32,
    /// Whether the strategy's whole space ran.
    pub completed: bool,
    /// Whether the cancel token stopped the search (then the report is partial).
    pub cancelled: bool,
    /// Why it ended.
    pub stop: StopJson,
    /// The exact coverage claim.
    pub coverage: String,
    /// One line: coverage and finding.
    pub summary: String,
    /// Search runs made.
    pub runs: usize,
    /// Runs spent minimising.
    pub minimisation_runs: usize,
    /// The highest choice index a search run reached.
    pub max_choice_index_seen: Option<usize>,
    /// Outcome counts per choice point, over the search runs.
    pub sites: Vec<SiteJson>,
    /// Failing schedules, lowest-numbered first.
    pub counterexamples: Vec<CounterexampleJson>,
}

impl ExploreReport {
    pub(crate) fn new(report: &ExplorationReport) -> Result<Self, ScenarioError> {
        let stop = match report.stop {
            StopReason::Finished => StopJson::Finished,
            StopReason::Counterexample { schedule } => StopJson::Counterexample { schedule },
            StopReason::MaxRuns(max_runs) => StopJson::MaxRuns { max_runs },
            StopReason::StopRequested => StopJson::Cancelled,
        };
        Ok(Self {
            schema: SCENARIO_SCHEMA,
            completed: report.completed,
            cancelled: stop == StopJson::Cancelled,
            stop,
            coverage: report.coverage.clone(),
            summary: report.summary(),
            runs: report.runs,
            minimisation_runs: report.minimisation_runs,
            max_choice_index_seen: report.max_choice_index_seen,
            sites: report
                .sites
                .iter()
                .map(|(point, counts)| SiteJson {
                    point: point.clone(),
                    outcomes: counts.iter().map(|(o, n)| (*o, *n)).collect(),
                })
                .collect(),
            counterexamples: report
                .counterexamples
                .iter()
                .map(CounterexampleJson::from)
                .collect(),
        })
    }

    /// The report as JSON text.
    ///
    /// # Errors
    /// [`ScenarioError::Explore`] (`codec`) if serialisation fails (not expected for these types).
    pub fn to_json(&self) -> Result<String, ScenarioError> {
        serde_json::to_string(self).map_err(|e| ScenarioError::Explore {
            kind: "codec",
            message: e.to_string(),
        })
    }
}

/// An explorer error as a scenario error with a stable kind.
pub(crate) fn explorer_error<E: Display>(error: &ExplorerError<E>) -> ScenarioError {
    let kind = match error {
        ExplorerError::InvalidOptions(_) => "invalid_options",
        ExplorerError::Nondeterministic { .. } => "nondeterministic",
        ExplorerError::Choice { .. } => "choice",
        ExplorerError::Scenario { .. } => "scenario",
        ExplorerError::ReplayMismatch { .. } => "replay_mismatch",
        ExplorerError::InvalidCounterexample(_) => "invalid_counterexample",
    };
    ScenarioError::Explore {
        kind,
        message: error.to_string(),
    }
}

/// Reads a choice log: the log object itself, or a counterexample of a report (its `choice_log`).
///
/// # Errors
/// [`ScenarioError::Parse`] for text that is neither; [`ScenarioError::Explore`] (`invalid_log`) for another log
/// version.
pub fn choice_log_from_json(text: &str) -> Result<ChoiceLog, ScenarioError> {
    let value: serde_json::Value = super::parse(text)?;
    let inner = value.get("choice_log").cloned().unwrap_or(value);
    let log: ChoiceLog = serde_json::from_value(inner).map_err(|e| ScenarioError::Parse {
        path: String::new(),
        line: 0,
        column: 0,
        message: format!("not a choice log: {e}"),
    })?;
    if log.version != ChoiceLog::CURRENT_VERSION {
        return Err(ScenarioError::Explore {
            kind: "invalid_log",
            message: format!("choice log version {}", log.version),
        });
    }
    Ok(log)
}
