// Copyright (c) 2026 the Sarita project authors

//! Online checking of a run, one observation at a time.

use super::evaluator::{TraceError, TraceEvaluator};
use super::formula::TemporalFormula;
use super::property::SimProperty;
use super::step::{MonitorStep, StepProperty};
use super::verdict::{Scope, TraceSample, Verdict, Witness};
use crate::observation::SimObservation;
use crate::time::VirtualTime;
use thiserror::Error;

/// Errors raised by [`TraceMonitor`] and the adapters built on it.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TraceMonitorError {
    /// A formula with `Always`, `Eventually`, `Until` or `WeakUntil` given as bounded: check it offline with
    /// [`TraceEvaluator`].
    #[error("formula '{name}' is not bounded: check it offline with TraceEvaluator")]
    UnboundedFormula {
        /// The formula's name.
        name: String,
    },
    /// A rewind to a keyframe the adapter kept no monitor state for (it was attached after that keyframe).
    #[error("no monitor state kept for the keyframe at {at}")]
    NoKeyframeState {
        /// The keyframe's time.
        at: VirtualTime,
    },
    /// [`TraceMonitor::restore`] was given a state saved from a monitor with other properties.
    #[error("the saved monitor state does not match this monitor's properties")]
    StateMismatch,
}

/// One property's verdict from [`TraceMonitor::finish`].
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorReport {
    /// The property's name.
    pub name: String,
    /// Its verdict.
    pub verdict: Verdict,
}

/// One property's running status: the least margin seen while it held, and its first violation.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Status {
    pub(super) minimum: f64,
    pub(super) witness: Option<Witness>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            minimum: f64::INFINITY,
            witness: None,
        }
    }
}

/// Everything a [`TraceMonitor`] has learned from its observations: a plain value, so an adapter can save it at a
/// keyframe ([`TraceMonitor::save`]) and rewind to it ([`TraceMonitor::restore`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorState<S> {
    pub(super) first_violation: Option<(String, Witness)>,
    /// The state at the first violation's witness (Swift's `Witness.state`).
    pub(super) first_violation_state: Option<S>,
    pub(super) observation_count: usize,
    pub(super) previous: Option<TraceSample<S>>,
    pub(super) invariant_status: Vec<Status>,
    pub(super) step_status: Vec<Status>,
    pub(super) bounded_status: Vec<Status>,
    /// The samples from the oldest undecided bounded index on; `buffer[0]` is observation `buffer_start`.
    pub(super) buffer: Vec<TraceSample<S>>,
    pub(super) buffer_start: usize,
    /// Per bounded formula, the first observation index not yet decided.
    pub(super) undecided: Vec<usize>,
}

impl<S> MonitorState<S> {
    /// The number of observations made when this state was saved.
    #[must_use]
    pub fn observation_count(&self) -> usize {
        self.observation_count
    }
}

/// Online checking of a run, one observation at a time.
///
/// - State properties (`invariants`, each read as `Always`) and step properties are checked at every observation;
///   the first violation is kept with its witness (and the run's choice index) and, with `stop_on_violation`,
///   [`TraceMonitor::observe`] asks the run to stop.
/// - Bounded formulas ([`TemporalFormula::is_bounded`], also read as `Always`) are decided at each observation
///   index as soon as the samples buffered settle them, at the latest when their windows close; the buffer keeps
///   the samples from the oldest undecided index on. Deciding costs one evaluation of the buffer per observation.
/// - Unbounded formulas are left to [`TraceEvaluator`] on the whole trace.
///
/// The monitor is a plain value: cloning it, or [`save`](Self::save) and [`restore`](Self::restore), rewinds it.
#[derive(Debug, Clone)]
pub struct TraceMonitor<S> {
    pub(super) invariants: Vec<SimProperty<S>>,
    pub(super) step_properties: Vec<StepProperty<S, MonitorStep>>,
    pub(super) bounded_formulas: Vec<(String, TemporalFormula<S>)>,
    /// Whether [`TraceMonitor::observe`] asks the run to stop at a violation.
    pub stop_on_violation: bool,
    pub(super) state: MonitorState<S>,
}

impl<S> TraceMonitor<S> {
    /// A monitor for these properties. Bounded formulas are given with their names.
    ///
    /// # Errors
    /// [`TraceMonitorError::UnboundedFormula`] for the first formula an online monitor cannot decide.
    pub fn new(
        invariants: Vec<SimProperty<S>>,
        step_properties: Vec<StepProperty<S, MonitorStep>>,
        bounded_formulas: Vec<(String, TemporalFormula<S>)>,
        stop_on_violation: bool,
    ) -> Result<Self, TraceMonitorError> {
        if let Some((name, _)) = bounded_formulas.iter().find(|(_, f)| !f.is_bounded()) {
            return Err(TraceMonitorError::UnboundedFormula { name: name.clone() });
        }
        let state = MonitorState {
            first_violation: None,
            first_violation_state: None,
            observation_count: 0,
            previous: None,
            invariant_status: vec![Status::default(); invariants.len()],
            step_status: vec![Status::default(); step_properties.len()],
            bounded_status: vec![Status::default(); bounded_formulas.len()],
            buffer: Vec::new(),
            buffer_start: 0,
            undecided: vec![0; bounded_formulas.len()],
        };
        Ok(Self {
            invariants,
            step_properties,
            bounded_formulas,
            stop_on_violation,
            state,
        })
    }

    /// The state properties.
    #[must_use]
    pub fn invariants(&self) -> &[SimProperty<S>] {
        &self.invariants
    }

    /// The step properties.
    #[must_use]
    pub fn step_properties(&self) -> &[StepProperty<S, MonitorStep>] {
        &self.step_properties
    }

    /// The bounded formulas with their names.
    #[must_use]
    pub fn bounded_formulas(&self) -> &[(String, TemporalFormula<S>)] {
        &self.bounded_formulas
    }

    /// The first violation of any property, with that property's name.
    #[must_use]
    pub fn first_violation(&self) -> Option<(&str, &Witness)> {
        self.state
            .first_violation
            .as_ref()
            .map(|(name, witness)| (name.as_str(), witness))
    }

    /// The number of observations made.
    #[must_use]
    pub fn observation_count(&self) -> usize {
        self.state.observation_count
    }

    /// What the monitor has learned so far, by reference.
    #[must_use]
    pub fn state(&self) -> &MonitorState<S> {
        &self.state
    }

    /// Checks `state`, observed at `observation`. Returns `true` when a property was violated here (for the first
    /// time) and `stop_on_violation` is set. The state is cloned into the monitor's buffer when it has bounded
    /// formulas.
    ///
    /// # Errors
    /// [`TraceError::UnsortedTrace`] if time went backwards; the monitor is then unchanged.
    pub fn observe(&mut self, observation: &SimObservation, state: S) -> Result<bool, TraceError>
    where
        S: Clone,
    {
        let index = self.state.observation_count;
        let sample = TraceSample {
            time: observation.time,
            state,
            choice_index: observation.choice_index,
        };
        if let Some(previous) = &self.state.previous
            && sample.time < previous.time
        {
            return Err(TraceError::UnsortedTrace {
                index,
                time: sample.time,
                previous: previous.time,
            });
        }
        self.state.observation_count += 1;
        let had_violation = self.state.first_violation.is_some();
        let mut violated = self.check_invariants(index, &sample);
        if let Some(previous) = self.state.previous.take() {
            let step = MonitorStep::new(observation.point.clone(), previous.time, sample.time);
            violated = self.check_steps(index, &previous, &step, &sample) || violated;
        }
        if self.bounded_formulas.is_empty() {
            self.state.previous = Some(sample);
        } else {
            self.state.previous = Some(sample.clone());
            self.state.buffer.push(sample);
            violated = self.decide_bounded()? || violated;
        }
        if !had_violation {
            self.keep_violation_state();
        }
        Ok(violated && self.stop_on_violation)
    }

    /// One verdict per property, in the order invariants, step properties, bounded formulas. It reads the
    /// monitor only, so it gives the status after any observation, and the final report after the last.
    ///
    /// # Errors
    /// [`TraceError`] from evaluating the undecided bounded indices.
    pub fn finish(&self) -> Result<Vec<MonitorReport>, TraceError> {
        let count = self.state.observation_count;
        let mut reports = Vec::new();
        for (property, status) in self.invariants.iter().zip(&self.state.invariant_status) {
            let verdict = Self::verdict(status, count > 0, "no observations");
            reports.push(Self::report(property.name(), verdict));
        }
        for (property, status) in self.step_properties.iter().zip(&self.state.step_status) {
            let verdict = Self::verdict(status, count > 1, "fewer than two observations");
            reports.push(Self::report(property.name(), verdict));
        }
        for (k, (name, formula)) in self.bounded_formulas.iter().enumerate() {
            let status = &self.state.bounded_status[k];
            let start = self.state.undecided[k];
            let open = &self.state.buffer[start - self.state.buffer_start..];
            if status.witness.is_some() || open.is_empty() {
                let verdict = Self::verdict(status, count > 0, "no observations");
                reports.push(Self::report(name, verdict));
                continue;
            }
            let always = TemporalFormula::always(formula.clone());
            let verdict = match TraceEvaluator::new(None).evaluate(&always, open)? {
                Verdict::Satisfied { margin, .. } => Verdict::Satisfied {
                    margin: margin.min(status.minimum),
                    scope: Scope::WithinTrace,
                },
                // Swift returns this witness with its index into the open part: make it global.
                Verdict::Violated(mut witness) => {
                    witness.index += start;
                    Verdict::Violated(witness)
                }
                inconclusive @ Verdict::Inconclusive { .. } => inconclusive,
            };
            reports.push(Self::report(name, verdict));
        }
        Ok(reports)
    }

    fn report(name: &str, verdict: Verdict) -> MonitorReport {
        MonitorReport {
            name: name.to_owned(),
            verdict,
        }
    }
}

impl<S> TraceMonitor<S> {
    /// Rewinds the monitor to a state [`save`](Self::save)d from it (or from a monitor with the same properties).
    ///
    /// # Errors
    /// [`TraceMonitorError::StateMismatch`] if the state has another number of properties; the monitor is then
    /// unchanged.
    pub fn restore(&mut self, state: MonitorState<S>) -> Result<(), TraceMonitorError> {
        let fits = state.invariant_status.len() == self.invariants.len()
            && state.step_status.len() == self.step_properties.len()
            && state.bounded_status.len() == self.bounded_formulas.len()
            && state.undecided.len() == self.bounded_formulas.len();
        if !fits {
            return Err(TraceMonitorError::StateMismatch);
        }
        self.state = state;
        Ok(())
    }
}
