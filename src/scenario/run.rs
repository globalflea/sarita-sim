// Copyright (c) 2026 the Sarita project authors

//! [`ScenarioRun`]: a scenario document running on the hybrid bridge, driven in bounded calls (the Rust half of
//! the C handle `SaritaSimHybrid`; usable on its own).

use super::build::{Built, build, build_monitor};
use super::doc::ScenarioDocument;
use super::error::ScenarioError;
use super::handler::ScenarioHandler;
use super::monitor::ScenarioMonitor;
use super::monitor_doc::MonitorDocument;
use super::native::ScenarioRegistry;
use super::observer::{DEFAULT_LOG_CAPACITY, ObservationBatch, ObservationLog, ScenarioObserver};
use super::oracle::RunOracle;
use super::validate::check_document;
use crate::hybrid::{HybridRunRequest, HybridRunStatus, HybridRunSummary, HybridSimulation};
use crate::time::VirtualTime;
use sarita_sim_dynamics::Registry;

/// How a call of [`ScenarioRun::step`] or [`ScenarioRun::scrub`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    /// The run reached its end (a scrub: its target).
    Finished,
    /// The step budget is spent; call again.
    Suspended,
    /// The clock is paused where the bridge must move it; resume and call again.
    Paused,
    /// A `stop` action ended the run early; `step` resumes it.
    Stopped,
    /// A monitor with `stop_on_violation` ended the run early; `step` resumes it.
    StoppedByMonitor,
}

impl RunOutcome {
    /// The snake-case name used in summaries.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Suspended => "suspended",
            Self::Paused => "paused",
            Self::Stopped => "stopped",
            Self::StoppedByMonitor => "stopped_by_monitor",
        }
    }
}

/// A scenario run (see the module documentation).
pub struct ScenarioRun {
    pub(crate) document: ScenarioDocument,
    pub(crate) hybrid: HybridSimulation,
    pub(crate) handler: ScenarioHandler,
    pub(crate) request: HybridRunRequest,
    pub(crate) oracle: RunOracle,
    pub(crate) monitors: Vec<ScenarioMonitor>,
    pub(crate) log: ObservationLog,
    pub(crate) last: Option<RunOutcome>,
    /// The end of the run a `step` or `step_until` left suspended or paused (see `run_step.rs`).
    pub(crate) pending_until: Option<VirtualTime>,
    pub(crate) last_summary: Option<HybridRunSummary>,
}

fn outcome_of(status: &HybridRunStatus) -> RunOutcome {
    match status {
        HybridRunStatus::Finished(s) if s.stopped_by_observer => RunOutcome::StoppedByMonitor,
        HybridRunStatus::Finished(s) if s.stopped_by_handler => RunOutcome::Stopped,
        HybridRunStatus::Finished(_) => RunOutcome::Finished,
        HybridRunStatus::Suspended { .. } => RunOutcome::Suspended,
        HybridRunStatus::Paused { .. } => RunOutcome::Paused,
    }
}

impl ScenarioRun {
    /// Parses, validates and builds a scenario with the built-in system registry.
    ///
    /// # Errors
    /// [`ScenarioError::Parse`] or [`ScenarioError::Invalid`], naming the JSON path.
    pub fn from_json(text: &str) -> Result<Self, ScenarioError> {
        Self::with_registry(
            ScenarioDocument::from_json(text)?,
            &ScenarioRegistry::built_in(),
        )
    }

    /// Validates and builds `document`, building `model` systems from `registry` (the escape hatch for native
    /// systems, whose equations are Rust code instead of data).
    ///
    /// # Errors
    /// [`ScenarioError::Invalid`] naming the JSON path.
    pub fn new(document: ScenarioDocument, registry: &Registry) -> Result<Self, ScenarioError> {
        Self::with_registry(document, &ScenarioRegistry::new(registry.clone()))
    }

    /// Validates and builds `document` with `registry`'s systems and native actions.
    ///
    /// # Errors
    /// [`ScenarioError::Invalid`] naming the JSON path (`unknown_native` for an action it does not hold).
    pub fn with_registry(
        document: ScenarioDocument,
        registry: &ScenarioRegistry,
    ) -> Result<Self, ScenarioError> {
        check_document(&document)?;
        let built = build(&document, registry)?;
        Ok(Self::from_built(document, built))
    }

    pub(crate) fn from_built(document: ScenarioDocument, built: Built) -> Self {
        let Built {
            hybrid,
            handler,
            request,
            oracle,
            monitors,
        } = built;
        Self {
            document,
            hybrid,
            handler,
            request,
            oracle,
            monitors,
            log: ObservationLog::new(DEFAULT_LOG_CAPACITY),
            last: None,
            pending_until: None,
            last_summary: None,
        }
    }

    /// The document.
    #[must_use]
    pub fn document(&self) -> &ScenarioDocument {
        &self.document
    }

    /// The bridge (model, clock, event list, keyframes).
    #[must_use]
    pub fn hybrid(&self) -> &HybridSimulation {
        &self.hybrid
    }

    /// The clock's time.
    #[must_use]
    pub fn time(&self) -> VirtualTime {
        self.hybrid.clock().now()
    }

    /// The run's end.
    #[must_use]
    pub fn until(&self) -> VirtualTime {
        self.request.until
    }

    /// How the last call ended, `None` before the first.
    #[must_use]
    pub fn last_outcome(&self) -> Option<RunOutcome> {
        self.last
    }

    /// The summary of the last finished call (a run or a scrub's replay).
    #[must_use]
    pub fn last_summary(&self) -> Option<&HybridRunSummary> {
        self.last_summary.as_ref()
    }

    /// The monitors.
    #[must_use]
    pub fn monitors(&self) -> &[ScenarioMonitor] {
        &self.monitors
    }

    pub(crate) fn record(&mut self, status: &HybridRunStatus) -> RunOutcome {
        let outcome = outcome_of(status);
        if let HybridRunStatus::Finished(summary) = status {
            self.last_summary = Some(*summary);
        }
        self.last = Some(outcome);
        outcome
    }

    /// Moves the run to `target` by restoring the nearest keyframe at or before it and replaying, at most
    /// `max_steps` steps per call (`Suspended`: call again with the same target). `Finished` when the replay
    /// reached the target.
    ///
    /// # Errors
    /// [`ScenarioError::Run`] (`no_preceding_keyframe`, `already_running`, `not_whole_micros`, …).
    pub fn scrub(
        &mut self,
        target: VirtualTime,
        max_steps: Option<u64>,
    ) -> Result<RunOutcome, ScenarioError> {
        let mut observer = ScenarioObserver {
            log: &mut self.log,
            monitors: &mut self.monitors,
        };
        let result = self.hybrid.scrub(
            target,
            max_steps,
            &mut self.oracle,
            &mut self.handler,
            Some(&mut observer),
        );
        match result {
            Ok(status) => Ok(self.record(&status)),
            Err(e) => {
                self.last = None;
                Err(e.into())
            }
        }
    }

    /// Captures a keyframe now, between calls; returns its time.
    ///
    /// # Errors
    /// [`ScenarioError::Run`] (`already_running`, `no_run`).
    pub fn capture_keyframe(&mut self) -> Result<VirtualTime, ScenarioError> {
        let mut observer = ScenarioObserver {
            log: &mut self.log,
            monitors: &mut self.monitors,
        };
        let keyframe = self
            .hybrid
            .capture_keyframe(&mut self.oracle, Some(&mut observer))?;
        Ok(keyframe.virtual_time)
    }

    /// The times of the keyframes held, ascending.
    #[must_use]
    pub fn keyframe_times(&self) -> Vec<VirtualTime> {
        let mut times: Vec<VirtualTime> =
            self.hybrid.store().all().map(|k| k.virtual_time).collect();
        times.sort_unstable();
        times
    }

    /// Pauses or resumes the clock.
    pub fn set_paused(&mut self, paused: bool) {
        if paused {
            self.hybrid.clock_mut().pause();
        } else {
            self.hybrid.clock_mut().resume();
        }
    }

    /// Attaches a monitor (validated and checked against the model); returns its index.
    ///
    /// # Errors
    /// [`ScenarioError::Invalid`] naming the JSON path in the monitor document.
    pub fn add_monitor(&mut self, document: MonitorDocument) -> Result<usize, ScenarioError> {
        let monitor = build_monitor(self.hybrid.simulation().model(), document, "")?;
        self.monitors.push(monitor);
        Ok(self.monitors.len() - 1)
    }

    /// The observations since the last drain, joined with the events dispatched.
    pub fn drain_observations(&mut self) -> ObservationBatch {
        self.log.drain(&mut self.handler.dispatched)
    }

    /// Observations waiting to be drained.
    #[must_use]
    pub fn pending_observations(&self) -> usize {
        self.log.len()
    }
}
