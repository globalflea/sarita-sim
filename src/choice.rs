// Copyright (c) 2026 the Sarita project authors

//! Choice points and the oracle that decides them.
//!
//! Every non-deterministic decision of a run (a packet dropped or delivered, the order of simultaneous events, a
//! model's own decision) is a [`ChoicePoint`] decided by a [`ChoiceOracle`], so a run can be recorded, replayed and
//! steered.
//!
//! **Alignment rule:** a choice point consumes exactly the generator words it would consume with the plain
//! generator, whatever its outcome (natural, recorded, forced or replayed). Forcing one decision therefore never
//! shifts a later draw.

use sarita_core::algorithms::Xoshiro256StarStar;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// What kind of decision a choice point is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceKind {
    /// A mesh drop decision; outcome 1 = drop, 0 = deliver. Site `"<source>-><destination>"`.
    MeshDrop,
    /// The order of simultaneous events; the outcome is a position among the tied events.
    TieBreak,
    /// A decision declared by a model.
    Custom,
}

/// Where a decision is made. `site` is stable across runs: no random ids, sequence numbers or wall-clock values.
/// Ordered by kind, then site, then arity, so maps keyed by choice point iterate the same way everywhere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ChoicePoint {
    /// The kind of decision.
    pub kind: ChoiceKind,
    /// A stable name for the place the decision is made.
    pub site: String,
    /// Number of outcomes, at least 2; outcomes are `0..arity`.
    pub arity: usize,
}

impl ChoicePoint {
    /// A choice point of `kind` at `site` with `arity` outcomes.
    pub fn new(kind: ChoiceKind, site: impl Into<String>, arity: usize) -> Self {
        Self {
            kind,
            site: site.into(),
            arity,
        }
    }

    /// A model's own two-way decision.
    pub fn custom(site: impl Into<String>) -> Self {
        Self::new(ChoiceKind::Custom, site, 2)
    }

    /// A model's own decision among `arity` outcomes (Swift's `custom(_:arity:)`). An arity below 2 is accepted
    /// here and refused by [`ChoicePoint::validate`] when the point is decided, as for [`ChoicePoint::new`].
    pub fn custom_with_arity(site: impl Into<String>, arity: usize) -> Self {
        Self::new(ChoiceKind::Custom, site, arity)
    }

    /// Checks that the point has at least two outcomes and `outcome` is one of them. `index` is the choice's
    /// position in the run, for the error.
    pub fn validate(&self, outcome: usize, index: Option<usize>) -> Result<(), ChoiceError> {
        if self.arity < 2 {
            return Err(ChoiceError::InvalidArity(self.clone()));
        }
        if outcome >= self.arity {
            return Err(ChoiceError::OutcomeOutOfRange {
                index,
                point: self.clone(),
                outcome,
            });
        }
        Ok(())
    }

    /// Checks that the point can carry a yes/no decision (exactly two outcomes).
    pub fn validate_bernoulli(&self) -> Result<(), ChoiceError> {
        if self.arity == 2 {
            Ok(())
        } else {
            Err(ChoiceError::InvalidArity(self.clone()))
        }
    }
}

/// Errors raised by choice oracles and choice logs.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ChoiceError {
    /// A replay was asked for `actual` at choice `index`, but the log recorded `expected`: the model changed.
    #[error(
        "replay diverged at choice {index}: the log has {expected:?}, the run asked for {actual:?}"
    )]
    ReplayDiverged {
        /// Position of the choice in the run.
        index: usize,
        /// The point the log recorded there.
        expected: Box<ChoicePoint>,
        /// The point the run asked for.
        actual: Box<ChoicePoint>,
    },
    /// A replay was asked for choice `index`, past the end of the log.
    #[error("the choice log is exhausted at choice {index}")]
    LogExhausted {
        /// Position of the choice in the run.
        index: usize,
    },
    /// A choice point with fewer than two outcomes, or a yes/no decision at a point without exactly two.
    #[error("invalid arity for {0:?}")]
    InvalidArity(ChoicePoint),
    /// A natural, forced or logged outcome outside `0..arity`.
    #[error("outcome {outcome} is out of range for {point:?} (choice {index:?})")]
    OutcomeOutOfRange {
        /// Position of the choice in the run, when the oracle counts.
        index: Option<usize>,
        /// The choice point.
        point: ChoicePoint,
        /// The offending outcome.
        outcome: usize,
    },
    /// A choice log in a format this version cannot read.
    #[error("unsupported choice log version {0}")]
    UnsupportedLogVersion(u32),
    /// A choice log whose initial generator state is all zeros, a state no generator can reach.
    #[error("the choice log's initial generator state is all zeros")]
    InvalidInitialState,
    /// A reposition past the choices this oracle has made or logged.
    #[error("cannot reposition to choice {index}: only {available} are available")]
    RepositionOutOfRange {
        /// The requested position.
        index: usize,
        /// The number of choices made or logged.
        available: usize,
    },
    /// A choice log that could not be encoded or decoded.
    #[error("choice log: {0}")]
    Codec(String),
    /// A re-run did not repeat the decisions of the run it was derived from (another point, another natural
    /// outcome, or a forced choice never reached): the scenario depends on something besides its seed and choices.
    #[error("the run diverged from its parent at choice {index}: {detail}")]
    ScheduleDiverged {
        /// Position of the choice in the run.
        index: usize,
        /// What differed.
        detail: String,
    },
    /// A set of forced deviations that cannot be applied (two at one index, an outcome out of range, or an outcome
    /// equal to the natural one).
    #[error("invalid deviation at choice {index}: {detail}")]
    InvalidDeviation {
        /// The deviation's choice index.
        index: usize,
        /// What is wrong with it.
        detail: String,
    },
    /// A reposition asked of an oracle that cannot rewind (a random exploration's flip generator).
    #[error("this oracle cannot reposition")]
    RepositionUnsupported,
}

/// Whether a yes/no decision with probability `p` is a choice point: it is one only when both outcomes are possible.
#[must_use]
pub fn is_bernoulli_choice(p: f64) -> bool {
    p > 0.0 && p < 1.0
}

/// Source of decisions and draws for one run.
pub trait ChoiceOracle {
    /// A yes/no decision: `true` with probability `p`. Consumes one draw exactly when `p > 0`, whatever the
    /// outcome. It is a choice point (logged, forceable, counted) only when `0 < p < 1`; outcome 1 is `true`.
    /// A `p` that is not a number counts as 0.
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError>;

    /// A decision among `point.arity` outcomes. `natural` is what happens without steering (for ties, 0 = first
    /// in, first out). Consumes no draws.
    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError>;

    /// The oracle's generator, for plain draws.
    fn generator(&mut self) -> &mut Xoshiro256StarStar;

    /// Choices made so far in this run, or `None` if the oracle does not count.
    fn choice_index(&self) -> Option<usize>;

    /// Moves the oracle back to choice `index`: a recording truncates its log there, a replay continues from there.
    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError>;
}

/// The plain generator: natural outcomes, no log, no count.
impl ChoiceOracle for Xoshiro256StarStar {
    fn choose_bernoulli(&mut self, _point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        Ok(p > 0.0 && self.next_f64() < p)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        point.validate(natural, None)?;
        Ok(natural)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self
    }

    fn choice_index(&self) -> Option<usize> {
        None
    }

    fn reposition(&mut self, _index: usize) -> Result<(), ChoiceError> {
        Ok(())
    }
}
