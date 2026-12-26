// Copyright (c) 2026 the Sarita project authors

//! The oracle every explored run uses.

use super::counterexample::{Deviation, ExploredChoice, deviations_in, log_of};
use super::mode::{KeyedOutcomes, Mode};
use crate::choice::{ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint, is_bernoulli_choice};
use crate::choice_log::{ChoiceLog, RngSnapshot};
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::{BTreeMap, BTreeSet};

/// Owns the run's generator and makes, steers and records every decision, so the record is always what the run
/// took. Draws follow the alignment rule: a yes/no decision draws once whatever its outcome, so steering never
/// shifts a later draw.
///
/// An error the oracle returns is also kept ([`ExploringOracle::fault`]), so the explorer reports it even when
/// the scenario turns it into its own error or ignores it.
#[derive(Debug, Clone)]
pub struct ExploringOracle {
    seed: Option<u64>,
    initial: RngSnapshot,
    generator: Xoshiro256StarStar,
    choices: Vec<ExploredChoice>,
    mode: Mode,
    fault: Option<ChoiceError>,
}

impl ExploringOracle {
    fn with_mode(seed: u64, mode: Mode) -> Self {
        let generator = Xoshiro256StarStar::new(seed);
        Self {
            seed: Some(seed),
            initial: RngSnapshot::of(&generator),
            generator,
            choices: Vec::new(),
            mode,
            fault: None,
        }
    }

    /// The natural run of the generator seeded with `seed`: every decision takes its natural outcome.
    #[must_use]
    pub fn natural(seed: u64) -> Self {
        Self::scheduled_unchecked(seed, BTreeMap::new(), Vec::new())
    }

    /// A run that takes `deviations` (by choice index) and natural outcomes elsewhere. Fails for two deviations at
    /// one index, an arity below 2, or an outcome or natural outcome out of range or equal to each other.
    pub fn with_deviations(seed: u64, deviations: Vec<Deviation>) -> Result<Self, ChoiceError> {
        let mut by_index = BTreeMap::new();
        for deviation in deviations {
            let index = deviation.index;
            let point = &deviation.point;
            let invalid = |detail: String| ChoiceError::InvalidDeviation { index, detail };
            point.validate(deviation.outcome, Some(index))?;
            point.validate(deviation.natural, Some(index))?;
            if deviation.outcome == deviation.natural {
                return Err(invalid(format!(
                    "outcome {} is the natural one",
                    deviation.outcome
                )));
            }
            if by_index.insert(index, deviation).is_some() {
                return Err(invalid("two deviations at this index".to_owned()));
            }
        }
        Ok(Self::scheduled_unchecked(seed, by_index, Vec::new()))
    }

    /// A search run: validated `deviations` and the parent run's record up to the last of them.
    pub(crate) fn scheduled_unchecked(
        seed: u64,
        deviations: BTreeMap<usize, Deviation>,
        expected: Vec<ExploredChoice>,
    ) -> Self {
        Self::with_mode(
            seed,
            Mode::Scheduled {
                deviations,
                expected,
            },
        )
    }

    /// A run that forces outcome `o` at the `n`-th occurrence of point `p` for each `((p, n), o)` in `forced`.
    /// Removing one entry never moves another onto a different decision, which index-based forcing can do.
    #[must_use]
    pub fn keyed(seed: u64, forced: KeyedOutcomes) -> Self {
        Self::with_mode(
            seed,
            Mode::Keyed {
                forced,
                occurrences: BTreeMap::new(),
            },
        )
    }

    /// A random run: each choice of a kind in `kinds` (all kinds when `None`) takes, with `probability`, a
    /// uniformly chosen other outcome. The flips come from a generator seeded with `flip_seed`, so the model's
    /// draws are the natural run's.
    #[must_use]
    pub fn random(
        seed: u64,
        flip_seed: u64,
        probability: f64,
        kinds: Option<BTreeSet<ChoiceKind>>,
    ) -> Self {
        let flips = Xoshiro256StarStar::new(flip_seed);
        Self::with_mode(
            seed,
            Mode::Random {
                flips,
                probability,
                kinds,
            },
        )
    }

    /// A replay of `log`: its generator state and its outcomes, whose points must match the run's. Unlike a
    /// [`crate::ReplayOracle`] it records natural outcomes too, so [`ExploringOracle::taken_deviations`] works.
    pub fn replaying(log: ChoiceLog) -> Result<Self, ChoiceError> {
        if log.version != ChoiceLog::CURRENT_VERSION {
            return Err(ChoiceError::UnsupportedLogVersion(log.version));
        }
        let generator = log.initial_state.generator()?;
        Ok(Self {
            seed: log.seed,
            initial: log.initial_state,
            generator,
            choices: Vec::new(),
            mode: Mode::Replay { log },
            fault: None,
        })
    }

    /// Every choice made so far, in order.
    #[must_use]
    pub fn choices(&self) -> &[ExploredChoice] {
        &self.choices
    }

    /// Ends the run and returns its choices.
    #[must_use]
    pub fn into_choices(self) -> Vec<ExploredChoice> {
        self.choices
    }

    /// The deviations this run took (choices whose outcome differs from the natural one).
    #[must_use]
    pub fn taken_deviations(&self) -> Vec<Deviation> {
        deviations_in(&self.choices)
    }

    /// The run's choices as a log that replays it.
    #[must_use]
    pub fn log(&self) -> ChoiceLog {
        log_of(self.seed, self.initial, &self.choices)
    }

    /// The first error this oracle returned, if any.
    #[must_use]
    pub fn fault(&self) -> Option<&ChoiceError> {
        self.fault.as_ref()
    }

    /// Whether a replay used every logged choice (`true` outside replay mode).
    #[must_use]
    pub fn replay_is_complete(&self) -> bool {
        match &self.mode {
            Mode::Replay { log } => self.choices.len() == log.entries.len(),
            _ => true,
        }
    }

    /// The lowest forced choice index the run never reached (scheduled mode), if any.
    #[must_use]
    pub fn unreached_deviation(&self) -> Option<usize> {
        match &self.mode {
            Mode::Scheduled { deviations, .. } => deviations
                .range(self.choices.len()..)
                .next()
                .map(|(index, _)| *index),
            _ => None,
        }
    }

    fn keep<T>(&mut self, result: Result<T, ChoiceError>) -> Result<T, ChoiceError> {
        if let Err(error) = &result {
            self.fault.get_or_insert_with(|| error.clone());
        }
        result
    }

    fn decide(
        &mut self,
        point: &ChoicePoint,
        natural: usize,
        probability: Option<f64>,
    ) -> Result<usize, ChoiceError> {
        let steered = self.mode.steer(self.choices.len(), point, natural);
        let outcome = self.keep(steered)?;
        let checked = point.validate(outcome, Some(self.choices.len()));
        self.keep(checked)?;
        self.choices.push(ExploredChoice {
            point: point.clone(),
            outcome,
            natural,
            probability,
        });
        Ok(outcome)
    }
}

impl ChoiceOracle for ExploringOracle {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        if p.is_nan() || p <= 0.0 {
            return Ok(false);
        }
        let draw = self.generator.next_f64();
        if !is_bernoulli_choice(p) {
            return Ok(draw < p);
        }
        let checked = point.validate_bernoulli();
        self.keep(checked)?;
        Ok(self.decide(point, usize::from(draw < p), Some(p))? == 1)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        let checked = point.validate(natural, Some(self.choices.len()));
        self.keep(checked)?;
        self.decide(point, natural, None)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        &mut self.generator
    }

    fn choice_index(&self) -> Option<usize> {
        Some(self.choices.len())
    }

    /// Truncates the record to `index` choices; the generator is not moved (restore it separately). A random run
    /// cannot rewind its flip generator and returns `RepositionUnsupported`.
    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        let available = self.choices.len();
        if index > available {
            return Err(ChoiceError::RepositionOutOfRange { index, available });
        }
        match &mut self.mode {
            Mode::Random { .. } => return Err(ChoiceError::RepositionUnsupported),
            Mode::Keyed { occurrences, .. } => {
                occurrences.clear();
                for choice in self.choices.iter().take(index) {
                    *occurrences.entry(choice.point.clone()).or_insert(0) += 1;
                }
            }
            Mode::Scheduled { .. } | Mode::Replay { .. } => {}
        }
        self.choices.truncate(index);
        Ok(())
    }
}
