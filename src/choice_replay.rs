// Copyright (c) 2026 the Sarita project authors

//! Oracles that steer a run: replay a recorded log, or force chosen decisions.

use crate::choice::{ChoiceError, ChoiceOracle, ChoicePoint, is_bernoulli_choice};
use crate::choice_log::ChoiceLog;
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::BTreeMap;

/// Replays a [`ChoiceLog`]: draws come from the log's initial generator state, decisions from its entries. Each
/// choice point consumes the draws the original consumed (the alignment rule), so every draw matches too.
#[derive(Debug, Clone)]
pub struct ReplayOracle {
    log: ChoiceLog,
    generator: Xoshiro256StarStar,
    cursor: usize,
}

impl ReplayOracle {
    /// A replay of `log` from its start. Fails for another log version or an all-zero generator state.
    pub fn new(log: ChoiceLog) -> Result<Self, ChoiceError> {
        if log.version != ChoiceLog::CURRENT_VERSION {
            return Err(ChoiceError::UnsupportedLogVersion(log.version));
        }
        let generator = log.initial_state.generator()?;
        Ok(Self {
            log,
            generator,
            cursor: 0,
        })
    }

    /// Whether every logged choice has been replayed.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.cursor == self.log.entries.len()
    }

    /// The log being replayed.
    #[must_use]
    pub fn log(&self) -> &ChoiceLog {
        &self.log
    }

    fn next(&mut self, point: &ChoicePoint) -> Result<usize, ChoiceError> {
        let index = self.cursor;
        let entry = self
            .log
            .entries
            .get(index)
            .ok_or(ChoiceError::LogExhausted { index })?;
        if entry.point != *point {
            return Err(ChoiceError::ReplayDiverged {
                index,
                expected: Box::new(entry.point.clone()),
                actual: Box::new(point.clone()),
            });
        }
        let outcome = entry.outcome;
        point.validate(outcome, Some(index))?;
        self.cursor += 1;
        Ok(outcome)
    }
}

impl ChoiceOracle for ReplayOracle {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        if p.is_nan() || p <= 0.0 {
            return Ok(false);
        }
        let draw = self.generator.next_f64();
        if !is_bernoulli_choice(p) {
            return Ok(draw < p);
        }
        point.validate_bernoulli()?;
        Ok(self.next(point)? == 1)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        point.validate(natural, Some(self.cursor))?;
        self.next(point)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        &mut self.generator
    }

    fn choice_index(&self) -> Option<usize> {
        Some(self.cursor)
    }

    /// Continues the replay from entry `index`. The generator is not moved: restore it separately when rewinding.
    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        let available = self.log.entries.len();
        if index > available {
            return Err(ChoiceError::RepositionOutOfRange { index, available });
        }
        self.cursor = index;
        Ok(())
    }
}

/// Overrides chosen decisions (by choice index) and leaves the rest to `base`. `base` is always asked first, so it
/// consumes the same draws whatever is forced (the alignment rule); only the outcome is replaced.
#[derive(Debug, Clone)]
pub struct ForcingOracle<B: ChoiceOracle> {
    base: B,
    forced: BTreeMap<usize, usize>,
    index: usize,
}

impl<B: ChoiceOracle> ForcingOracle<B> {
    /// Forces the outcome of each choice index in `forced`.
    pub fn new(base: B, forced: BTreeMap<usize, usize>) -> Self {
        Self {
            base,
            forced,
            index: 0,
        }
    }

    /// Forces the first `prefix.len()` choices to `prefix`, then leaves decisions to `base`.
    pub fn with_prefix(base: B, prefix: &[usize]) -> Self {
        Self::new(base, prefix.iter().copied().enumerate().collect())
    }

    /// The wrapped oracle.
    pub fn base(&self) -> &B {
        &self.base
    }

    fn outcome(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        let chosen = self.forced.get(&self.index).copied().unwrap_or(natural);
        point.validate(chosen, Some(self.index))?;
        self.index += 1;
        Ok(chosen)
    }
}

impl<B: ChoiceOracle> ChoiceOracle for ForcingOracle<B> {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        let natural = self.base.choose_bernoulli(point, p)?;
        if !is_bernoulli_choice(p) {
            return Ok(natural);
        }
        point.validate_bernoulli()?;
        Ok(self.outcome(point, usize::from(natural))? == 1)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        let natural = self.base.choose(point, natural)?;
        self.outcome(point, natural)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self.base.generator()
    }

    fn choice_index(&self) -> Option<usize> {
        Some(self.index)
    }

    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        if index > self.index {
            return Err(ChoiceError::RepositionOutOfRange {
                index,
                available: self.index,
            });
        }
        self.base.reposition(index)?;
        self.index = index;
        Ok(())
    }
}
