// Copyright (c) 2026 the Sarita project authors

//! What an explored run must satisfy, checked by the online monitor and the offline evaluator, and the violation a
//! run reports (Swift `ExplorationProperties`, `ScenarioViolation` and its `ScenarioRun<State>`).

use super::scenario::{Failure, ScenarioRun};
use crate::time::VirtualTime;
use crate::verification::{
    MonitorStep, SimProperty, StepProperty, TemporalFormula, TraceError, TraceEvaluator,
    TraceMonitor, TraceMonitorError, TraceSample, Verdict, Witness,
};

/// What an explored run must satisfy: online properties, checked by a [`TraceMonitor`] during the run (which stops
/// at the first violation), and offline formulas, checked by [`TraceEvaluator`] on the whole trace after it.
#[derive(Debug, Clone)]
pub struct ExplorationProperties<S> {
    /// State properties, each read as `Always` and checked at every observation.
    pub invariants: Vec<SimProperty<S>>,
    /// Properties of each step between two observations.
    pub step_properties: Vec<StepProperty<S, MonitorStep>>,
    /// Bounded formulas, each read as `Always` and decided online.
    pub bounded_formulas: Vec<(String, TemporalFormula<S>)>,
    /// Any formula, evaluated at the first sample of the trace after the run; only a violation fails a run.
    pub formulas: Vec<(String, TemporalFormula<S>)>,
}

impl<S> Default for ExplorationProperties<S> {
    fn default() -> Self {
        Self {
            invariants: Vec::new(),
            step_properties: Vec::new(),
            bounded_formulas: Vec::new(),
            formulas: Vec::new(),
        }
    }
}

impl<S: Clone> ExplorationProperties<S> {
    /// Properties with these invariants only.
    #[must_use]
    pub fn invariants(invariants: Vec<SimProperty<S>>) -> Self {
        Self {
            invariants,
            ..Self::default()
        }
    }

    /// A monitor for the online properties, stopping at the first violation.
    ///
    /// # Errors
    /// [`TraceMonitorError::UnboundedFormula`] for a bounded formula that is not.
    pub fn make_monitor(&self) -> Result<TraceMonitor<S>, TraceMonitorError> {
        TraceMonitor::new(
            self.invariants.clone(),
            self.step_properties.clone(),
            self.bounded_formulas.clone(),
            true,
        )
    }

    /// Whether a run must keep its trace (for the offline formulas).
    #[must_use]
    pub fn needs_trace(&self) -> bool {
        !self.formulas.is_empty()
    }

    /// The run's first failure: the online violation that stopped it, else the first offline formula violated on
    /// its trace (with its horizon). An inconclusive verdict never fails a run.
    ///
    /// # Errors
    /// [`TraceError`] from the offline evaluation.
    pub fn failure_of(
        &self,
        run: &MonitoredRun<S>,
    ) -> Result<Option<ScenarioViolation<S>>, TraceError> {
        if let Some(violation) = &run.violation {
            return Ok(Some(violation.clone()));
        }
        let evaluator = TraceEvaluator::new(run.horizon);
        for (name, formula) in &self.formulas {
            if let Verdict::Violated(witness) = evaluator.evaluate(formula, &run.trace)? {
                let state = witness.state_in(&run.trace).cloned();
                return Ok(Some(ScenarioViolation {
                    property: name.clone(),
                    witness,
                    state,
                }));
            }
        }
        Ok(None)
    }

    /// A run the scenario made itself, judged: its first failure ([`ExplorationProperties::failure_of`]) becomes
    /// the run's `violation` and its [`Failure`], so any hand-written model loop can be explored with these
    /// properties.
    ///
    /// # Errors
    /// [`TraceError`] from the offline evaluation.
    pub fn judge(
        &self,
        mut run: MonitoredRun<S>,
    ) -> Result<ScenarioRun<MonitoredRun<S>>, TraceError> {
        run.violation = self.failure_of(&run)?;
        let failure = run.violation.as_ref().map(ScenarioViolation::failure);
        Ok(ScenarioRun {
            output: run,
            failure,
        })
    }
}

/// A property's first violation in a run, with the state at its witness.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioViolation<S> {
    /// The violated property's name.
    pub property: String,
    /// Where and why.
    pub witness: Witness,
    /// The state at the witness (Swift's `Witness.state`); always present for violations found by
    /// [`ExplorationProperties::failure_of`] and the kernel scenarios.
    pub state: Option<S>,
}

impl<S> ScenarioViolation<S> {
    /// The explorer's view of it: the property, the witness's time and explanation. Two runs fail the same way
    /// when these are equal (the explanation names the witness's sample or observation index).
    #[must_use]
    pub fn failure(&self) -> Failure {
        Failure::new(self.property.clone(), self.witness.explanation.clone()).at(self.witness.time)
    }
}

/// What one monitored run produced (Swift's `ScenarioRun<State>`).
#[derive(Debug, Clone, PartialEq)]
pub struct MonitoredRun<S> {
    /// Every observation, if the run kept them (it does when there are offline formulas).
    pub trace: Vec<TraceSample<S>>,
    /// The trace holds every sample before this time (see [`TraceEvaluator::horizon`]); `None` when the monitor
    /// stopped the run.
    pub horizon: Option<VirtualTime>,
    /// The run's first failure: the online violation that stopped it, else the first offline formula violated.
    pub violation: Option<ScenarioViolation<S>>,
}

impl<S> Default for MonitoredRun<S> {
    fn default() -> Self {
        Self {
            trace: Vec::new(),
            horizon: None,
            violation: None,
        }
    }
}
