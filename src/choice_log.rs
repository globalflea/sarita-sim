// Copyright (c) 2026 the Sarita project authors

//! A run's decisions as data, and the oracle that records them.

use crate::choice::{ChoiceError, ChoiceOracle, ChoicePoint, is_bernoulli_choice};
use sarita_core::algorithms::Xoshiro256StarStar;
use serde::{Deserialize, Serialize};

/// The four state words of a generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngSnapshot {
    /// State word 0.
    pub s0: u64,
    /// State word 1.
    pub s1: u64,
    /// State word 2.
    pub s2: u64,
    /// State word 3.
    pub s3: u64,
}

impl RngSnapshot {
    /// The current state of `generator`, without drawing.
    #[must_use]
    pub fn of(generator: &Xoshiro256StarStar) -> Self {
        let (s0, s1, s2, s3) = generator.state();
        Self { s0, s1, s2, s3 }
    }

    /// A generator in this state, or `InvalidInitialState` for the all-zero state no generator can reach.
    pub fn generator(&self) -> Result<Xoshiro256StarStar, ChoiceError> {
        if self.s0 == 0 && self.s1 == 0 && self.s2 == 0 && self.s3 == 0 {
            return Err(ChoiceError::InvalidInitialState);
        }
        Ok(Xoshiro256StarStar::from_state(
            self.s0, self.s1, self.s2, self.s3,
        ))
    }
}

/// One decision of a run: the choice point and the outcome taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceEntry {
    /// Where the decision was made.
    pub point: ChoicePoint,
    /// The outcome taken, in `0..point.arity`.
    pub outcome: usize,
}

/// A run's decisions: the generator state it started from and every choice point with its outcome, in order.
/// Together they reproduce the run with a [`crate::ReplayOracle`], in any process.
///
/// The JSON form (sorted keys) is the same as the Swift implementation writes, so logs can be exchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceLog {
    /// The format version.
    pub version: u32,
    /// The seed the generator was made from, if known (informational; `initial_state` is what a replay uses).
    pub seed: Option<u64>,
    /// The generator's state when the recording started.
    pub initial_state: RngSnapshot,
    /// The decisions, in order.
    pub entries: Vec<ChoiceEntry>,
}

impl ChoiceLog {
    /// The format this version writes and reads.
    pub const CURRENT_VERSION: u32 = 1;

    /// An empty log starting from `initial_state`.
    #[must_use]
    pub fn new(seed: Option<u64>, initial_state: RngSnapshot) -> Self {
        Self {
            version: Self::CURRENT_VERSION,
            seed,
            initial_state,
            entries: Vec::new(),
        }
    }

    /// The outcomes alone, in order.
    #[must_use]
    pub fn outcomes(&self) -> Vec<usize> {
        self.entries.iter().map(|entry| entry.outcome).collect()
    }

    /// The log as JSON with sorted keys.
    pub fn encoded(&self) -> Result<String, ChoiceError> {
        // Through `Value`, whose maps are ordered by key, so the output does not depend on field order.
        let value = serde_json::to_value(self).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        serde_json::to_string(&value).map_err(|e| ChoiceError::Codec(e.to_string()))
    }

    /// The log byte for byte as Swift's `ChoiceLog.encoded()` writes it (`JSONEncoder` with `.sortedKeys`): like
    /// [`ChoiceLog::encoded`], but a `None` seed is omitted instead of written as
    /// `null`, and `/` is escaped as `\/`. Checked against the Swift-recorded logs in `tests/parity_choice_logs.rs`;
    /// sites with control characters other than `\n`, `\r` and `\t` are not covered by that check.
    pub fn encoded_swift_compatible(&self) -> Result<String, ChoiceError> {
        let mut value =
            serde_json::to_value(self).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        if let (None, Some(map)) = (self.seed, value.as_object_mut()) {
            map.remove("seed");
        }
        let text = serde_json::to_string(&value).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        // Outside strings, JSON never contains '/', so escaping every one escapes exactly those in strings.
        Ok(text.replace('/', "\\/"))
    }

    /// Reads a log written by [`ChoiceLog::encoded`], [`ChoiceLog::encoded_swift_compatible`] or Swift's
    /// `ChoiceLog.encoded()` (a missing `seed` is `None`, `\/` is `/`); another format version is
    /// `UnsupportedLogVersion`.
    pub fn decoded(text: &str) -> Result<Self, ChoiceError> {
        let log: Self =
            serde_json::from_str(text).map_err(|e| ChoiceError::Codec(e.to_string()))?;
        if log.version != Self::CURRENT_VERSION {
            return Err(ChoiceError::UnsupportedLogVersion(log.version));
        }
        Ok(log)
    }
}

/// Forwards every decision and draw to `base` and appends each choice point and its outcome to a log.
/// Place it outermost (`RecordingOracle<ForcingOracle<…>>`) so it logs the outcomes the run actually took.
#[derive(Debug, Clone)]
pub struct RecordingOracle<B: ChoiceOracle> {
    base: B,
    log: ChoiceLog,
}

impl<B: ChoiceOracle> RecordingOracle<B> {
    /// Starts recording from `base`'s current generator state.
    pub fn new(mut base: B, seed: Option<u64>) -> Self {
        let state = RngSnapshot::of(base.generator());
        Self {
            base,
            log: ChoiceLog::new(seed, state),
        }
    }

    /// The decisions recorded so far.
    pub fn log(&self) -> &ChoiceLog {
        &self.log
    }

    /// Ends the recording and returns its log.
    pub fn into_log(self) -> ChoiceLog {
        self.log
    }

    /// The wrapped oracle.
    pub fn base(&self) -> &B {
        &self.base
    }
}

impl RecordingOracle<Xoshiro256StarStar> {
    /// Records a run of the generator seeded with `seed`.
    #[must_use]
    pub fn seeded(seed: u64) -> Self {
        Self::new(Xoshiro256StarStar::new(seed), Some(seed))
    }
}

impl<B: ChoiceOracle> ChoiceOracle for RecordingOracle<B> {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        let outcome = self.base.choose_bernoulli(point, p)?;
        if is_bernoulli_choice(p) {
            point.validate_bernoulli()?;
            self.log.entries.push(ChoiceEntry {
                point: point.clone(),
                outcome: usize::from(outcome),
            });
        }
        Ok(outcome)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        let outcome = self.base.choose(point, natural)?;
        point.validate(outcome, Some(self.log.entries.len()))?;
        self.log.entries.push(ChoiceEntry {
            point: point.clone(),
            outcome,
        });
        Ok(outcome)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self.base.generator()
    }

    fn choice_index(&self) -> Option<usize> {
        Some(self.log.entries.len())
    }

    /// Truncates the log to its first `index` entries.
    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        let available = self.log.entries.len();
        if index > available {
            return Err(ChoiceError::RepositionOutOfRange { index, available });
        }
        self.base.reposition(index)?;
        self.log.entries.truncate(index);
        Ok(())
    }
}
