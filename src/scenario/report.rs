// Copyright (c) 2026 the Sarita project authors

//! The JSON a UI reads from a run: the summary and the monitors' status (schema 1). Margins are [`Num`]s (a JSON
//! number, or the 16-hex-digit bit pattern for the infinities and NaN); times are `u64` ns.

use super::SCENARIO_SCHEMA;
use super::error::ScenarioError;
use super::num::Num;
use super::run::ScenarioRun;
use crate::hybrid::HybridRunSummary;
use crate::verification::{Scope, TraceError, Verdict};
use serde::{Deserialize, Serialize};

/// What a run did so far.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScenarioSummary {
    /// Schema of the summary.
    pub schema: u32,
    /// The clock's time.
    pub time_ns: u64,
    /// The run's end.
    pub until_ns: u64,
    /// How the last call ended (`null` before the first, and after an error).
    pub status: Option<String>,
    /// Whether a run or scrub is suspended or paused between calls.
    pub running: bool,
    /// Whether the clock is paused.
    pub paused: bool,
    /// The summary of the last finished call.
    pub last_run: Option<RunSummaryJson>,
    /// Keyframes held.
    pub keyframes: usize,
    /// Observations waiting to be drained.
    pub pending_observations: usize,
    /// Monitors attached.
    pub monitors: usize,
    /// The top-level systems and what they store.
    pub systems: Vec<SystemJson>,
}

/// `HybridRunSummary` in JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummaryJson {
    /// The time reached.
    pub reached_ns: u64,
    /// Events dispatched, state events included.
    pub dispatched_events: usize,
    /// State events scheduled.
    pub state_events: usize,
    /// Keyframes captured.
    pub keyframes: usize,
    /// Ended by a `stop` action.
    pub stopped_by_handler: bool,
    /// Ended by a monitor.
    pub stopped_by_observer: bool,
}

impl From<&HybridRunSummary> for RunSummaryJson {
    fn from(s: &HybridRunSummary) -> Self {
        Self {
            reached_ns: s.reached.ticks(),
            dispatched_events: s.dispatched_events,
            state_events: s.state_events,
            keyframes: s.keyframes,
            stopped_by_handler: s.stopped_by_handler,
            stopped_by_observer: s.stopped_by_observer,
        }
    }
}

/// A top-level system and its store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemJson {
    /// The path.
    pub path: String,
    /// The type name.
    pub type_name: String,
    /// The stored variables, in order.
    pub stored: Vec<String>,
    /// Samples stored.
    pub samples: usize,
}

/// One property's verdict.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VerdictJson {
    /// The property's name.
    pub name: String,
    /// `satisfied`, `violated` or `inconclusive`.
    pub verdict: String,
    /// The margin (satisfied, violated), or the lower bound (inconclusive).
    pub margin: Num,
    /// `any_extension` or `within_trace` (satisfied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Where it failed (violated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_ns: Option<u64>,
    /// Why it failed, or what is pending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
}

fn verdict_json(name: &str, verdict: &Verdict) -> VerdictJson {
    let (kind, margin, scope, time, explanation) = match verdict {
        Verdict::Satisfied { margin, scope } => {
            let scope = match scope {
                Scope::AnyExtension => "any_extension",
                Scope::WithinTrace => "within_trace",
            };
            ("satisfied", *margin, Some(scope.to_string()), None, None)
        }
        Verdict::Violated(w) => (
            "violated",
            w.margin,
            None,
            Some(w.time.ticks()),
            Some(w.explanation.clone()),
        ),
        Verdict::Inconclusive { lower, pending, .. } => {
            ("inconclusive", *lower, None, None, Some(pending.clone()))
        }
    };
    VerdictJson {
        name: name.to_string(),
        verdict: kind.to_string(),
        margin: Num(margin),
        scope,
        time_ns: time,
        explanation,
    }
}

/// One monitor's status.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorStatusJson {
    /// The monitor's name.
    pub name: String,
    /// Observations made.
    pub observations: usize,
    /// The first violation of any of its properties.
    pub first_violation: Option<VerdictJson>,
    /// One verdict per property now (invariants, then formulas).
    pub verdicts: Vec<VerdictJson>,
}

/// Every monitor's status.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorStatusReport {
    /// Schema of the report.
    pub schema: u32,
    /// The monitors, in the order they were attached.
    pub monitors: Vec<MonitorStatusJson>,
}

impl ScenarioRun {
    /// The summary.
    #[must_use]
    pub fn summary(&self) -> ScenarioSummary {
        let model = self.hybrid.simulation().model();
        let systems = model
            .roots()
            .iter()
            .filter_map(|&id| {
                let path = model.path(id).ok()?;
                let type_name = model.type_name(id).ok()?.to_string();
                let store = model.results(id).ok();
                Some(SystemJson {
                    path,
                    type_name,
                    stored: store
                        .map(|s| s.store_names().map(str::to_string).collect())
                        .unwrap_or_default(),
                    samples: store.map_or(0, |s| s.len()),
                })
            })
            .collect();
        ScenarioSummary {
            schema: SCENARIO_SCHEMA,
            time_ns: self.time().ticks(),
            until_ns: self.until().ticks(),
            status: self.last.map(|o| o.name().to_string()),
            running: self.hybrid.is_running(),
            paused: self.hybrid.clock().is_paused(),
            last_run: self.last_summary.as_ref().map(RunSummaryJson::from),
            keyframes: self.hybrid.store().len(),
            pending_observations: self.pending_observations(),
            monitors: self.monitors.len(),
            systems,
        }
    }

    /// Every monitor's status now.
    ///
    /// # Errors
    /// The evaluator's, for a formula's undecided indices.
    pub fn monitor_status(&self) -> Result<MonitorStatusReport, TraceError> {
        let mut monitors = Vec::new();
        for m in &self.monitors {
            let reports = m.reports()?;
            let first = m
                .monitor()
                .first_violation()
                .map(|(name, w)| verdict_json(name, &Verdict::Violated(w.clone())));
            monitors.push(MonitorStatusJson {
                name: m.document().name.clone(),
                observations: m.monitor().observation_count(),
                first_violation: first,
                verdicts: reports
                    .iter()
                    .map(|r| verdict_json(&r.name, &r.verdict))
                    .collect(),
            });
        }
        Ok(MonitorStatusReport {
            schema: SCENARIO_SCHEMA,
            monitors,
        })
    }

    /// The stored series of `variable` of the system at `system`.
    ///
    /// # Errors
    /// [`ScenarioError::NotFound`] for an unknown system or a variable it does not store.
    pub fn series(&self, system: &str, variable: &str) -> Result<&[f64], ScenarioError> {
        let model = self.hybrid.simulation().model();
        let id = model
            .find(system)
            .map_err(|e| ScenarioError::NotFound(e.to_string()))?;
        let store = model
            .results(id)
            .map_err(|e| ScenarioError::NotFound(e.to_string()))?;
        store
            .series(variable)
            .map_err(|_| ScenarioError::NotFound(format!("{system} stores no '{variable}'")))
    }

    /// The sample times of the system at `system`'s store, in seconds.
    ///
    /// # Errors
    /// [`ScenarioError::NotFound`] for an unknown system.
    pub fn series_times(&self, system: &str) -> Result<&[f64], ScenarioError> {
        let model = self.hybrid.simulation().model();
        let id = model
            .find(system)
            .map_err(|e| ScenarioError::NotFound(e.to_string()))?;
        let store = model
            .results(id)
            .map_err(|e| ScenarioError::NotFound(e.to_string()))?;
        Ok(store.times())
    }
}
