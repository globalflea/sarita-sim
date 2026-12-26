// Copyright (c) 2026 the Sarita project authors

//! The decisions of an explored run, the deviations from its natural outcomes, and a failing schedule.

use super::scenario::Failure;
use crate::choice::{ChoiceError, ChoicePoint};
use crate::choice_log::{ChoiceEntry, ChoiceLog, RngSnapshot};
use serde::{Deserialize, Serialize};

/// One decision an explored run made: where, what it took, and what it would have taken unsteered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploredChoice {
    /// Where the decision was made.
    pub point: ChoicePoint,
    /// The outcome the run took.
    pub outcome: usize,
    /// The outcome without steering: `u < p` for a yes/no decision, the model's `natural` otherwise.
    pub natural: usize,
    /// The probability of outcome 1 for a yes/no decision; `None` for a positional one (ties, `choose`).
    pub probability: Option<f64>,
}

impl ExploredChoice {
    /// The deviation this choice is, at `index`, or `None` if it took its natural outcome.
    #[must_use]
    pub fn deviation(&self, index: usize) -> Option<Deviation> {
        (self.outcome != self.natural).then(|| Deviation {
            index,
            point: self.point.clone(),
            outcome: self.outcome,
            natural: self.natural,
            probability: self.probability,
        })
    }
}

/// "At choice `index`, which must be at `point`, take `outcome` instead of `natural`."
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deviation {
    /// Position of the choice in the run.
    pub index: usize,
    /// The choice point expected there.
    pub point: ChoicePoint,
    /// The outcome to take.
    pub outcome: usize,
    /// The outcome the run would take unsteered.
    pub natural: usize,
    /// `p` for a yes/no decision, `None` for a positional one.
    pub probability: Option<f64>,
}

impl Deviation {
    /// The probability of the deviated outcome (`p` or `1 − p`), or `None` for a positional point.
    #[must_use]
    pub fn likelihood(&self) -> Option<f64> {
        self.probability
            .map(|p| if self.outcome == 1 { p } else { 1.0 - p })
    }
}

/// The deviations among `choices`, in index order.
#[must_use]
pub(crate) fn deviations_in(choices: &[ExploredChoice]) -> Vec<Deviation> {
    choices
        .iter()
        .enumerate()
        .filter_map(|(index, choice)| choice.deviation(index))
        .collect()
}

/// The choice log of a run of the generator seeded with `seed` that made `choices`.
#[must_use]
pub(crate) fn log_of(
    seed: Option<u64>,
    initial: RngSnapshot,
    choices: &[ExploredChoice],
) -> ChoiceLog {
    let mut log = ChoiceLog::new(seed, initial);
    log.entries = choices
        .iter()
        .map(|choice| ChoiceEntry {
            point: choice.point.clone(),
            outcome: choice.outcome,
        })
        .collect();
    log
}

/// A failing schedule that replays exactly: its deviations, the choice log that reproduces it, and the failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Counterexample {
    /// The seed of the model's generator in the failing run.
    pub seed: u64,
    /// The schedule's number in search order (minimisation keeps the number it started from).
    pub schedule: usize,
    /// The choices that differ from their natural outcome, in index order.
    pub deviations: Vec<Deviation>,
    /// Every choice the run made until it ended or stopped at the failure; replay it with
    /// [`super::ScheduleExplorer::replay`] or a [`crate::ReplayOracle`].
    pub log: ChoiceLog,
    /// The failure.
    pub failure: Failure,
    /// Whether minimisation finished on it: no single deviation can be removed with the failure kept. `false` when
    /// it was not minimised or minimisation was stopped.
    pub minimal: bool,
}

impl Counterexample {
    /// The product of the deviated outcomes' probabilities: how often a natural run takes exactly these decisions
    /// at these points. `None` if a deviation is positional (a tie-break, `choose`); 1 with no deviations.
    #[must_use]
    pub fn likelihood(&self) -> Option<f64> {
        self.deviations.iter().try_fold(1.0, |product, deviation| {
            deviation.likelihood().map(|l| product * l)
        })
    }

    /// The counterexample as JSON with sorted keys.
    pub fn encoded(&self) -> Result<String, ChoiceError> {
        let value = serde_json::to_value(self).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        serde_json::to_string(&value).map_err(|e| ChoiceError::Codec(e.to_string()))
    }

    /// Reads a counterexample written by [`Counterexample::encoded`]; a log in another format version is
    /// `UnsupportedLogVersion`.
    pub fn decoded(text: &str) -> Result<Self, ChoiceError> {
        let counterexample: Self =
            serde_json::from_str(text).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        if counterexample.log.version != ChoiceLog::CURRENT_VERSION {
            return Err(ChoiceError::UnsupportedLogVersion(
                counterexample.log.version,
            ));
        }
        Ok(counterexample)
    }
}
