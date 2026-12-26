// Copyright (c) 2026 the Sarita project authors

//! What the explorer runs: a scenario, the failure a run can report, and the progress a stop check sees.

use crate::choice::ChoiceOracle;
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};

/// Why a run failed. Two failures are the same failure when all three fields are equal; minimisation only asks for
/// the same `property`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// The name of the property or check that failed.
    pub property: String,
    /// When it failed, if the scenario knows.
    pub time: Option<VirtualTime>,
    /// A readable account of the failure.
    pub description: String,
}

impl Failure {
    /// A failure of `property`, described by `description`, with no time.
    pub fn new(property: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            property: property.into(),
            time: None,
            description: description.into(),
        }
    }

    /// The same failure, at `time`.
    #[must_use]
    pub fn at(mut self, time: VirtualTime) -> Self {
        self.time = Some(time);
        self
    }
}

/// What one run of a scenario produced: its own output and, if it failed, why.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRun<O> {
    /// Whatever the scenario wants back from a run (a report, a trace); the explorer only hands it out on replay.
    pub output: O,
    /// The run's first failure, or `None` if it passed.
    pub failure: Option<Failure>,
}

impl<O> ScenarioRun<O> {
    /// A run that passed.
    pub fn passed(output: O) -> Self {
        Self {
            output,
            failure: None,
        }
    }

    /// A run that failed with `failure`.
    pub fn failed(output: O, failure: Failure) -> Self {
        Self {
            output,
            failure: Some(failure),
        }
    }
}

/// A model to explore. Each call of [`Scenario::run`] must build a fresh model and run it to the end (or to its
/// first failure) with the oracle it is given, taking every decision and every random draw from that oracle. A run
/// must be a function of the oracle alone: state carried from one call to the next, wall-clock time or other
/// randomness makes the search report `ExplorerError::Nondeterministic` (when it notices) or wrong results.
///
/// Any `FnMut(&mut dyn ChoiceOracle) -> Result<ScenarioRun<O>, E>` closure is a scenario; implement the trait on
/// a named type when the scenario carries its own setup (a parsed scenario file and its options).
pub trait Scenario {
    /// What a run hands back.
    type Output;
    /// The scenario's own error (a model error, an oracle error it passed on).
    type Error;

    /// Runs the model once, with `oracle` making every decision.
    fn run(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<ScenarioRun<Self::Output>, Self::Error>;

    /// Runs the model once like [`Scenario::run`], asking `interrupt` between the slices of a long run (a hybrid
    /// run's step budget, for example); when it returns `true` the run is abandoned and the result is `Ok(None)`.
    /// The explorer passes its stop check here, so a time limit also ends a long run. The default runs in one
    /// piece and never asks.
    fn run_interruptible(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
        interrupt: &mut dyn FnMut() -> bool,
    ) -> Result<Option<ScenarioRun<Self::Output>>, Self::Error> {
        let _ = interrupt;
        self.run(oracle).map(Some)
    }
}

impl<F, O, E> Scenario for F
where
    F: FnMut(&mut dyn ChoiceOracle) -> Result<ScenarioRun<O>, E>,
{
    type Output = O;
    type Error = E;

    fn run(&mut self, oracle: &mut dyn ChoiceOracle) -> Result<ScenarioRun<O>, E> {
        self(oracle)
    }
}

/// How far a search has gone, for the caller's stop check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    /// Search runs made so far.
    pub runs: usize,
    /// Minimisation runs made so far.
    pub minimisation_runs: usize,
}
