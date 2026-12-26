// Copyright (c) 2026 the Sarita project authors

//! The oracle of a scenario run: the plain generator seeded from `run.seed`, or a choice log replayed (a
//! counterexample of an exploration) and then natural outcomes once the log is used up.

use super::build::build;
use super::doc::ScenarioDocument;
use super::error::ScenarioError;
use super::native::ScenarioRegistry;
use super::run::ScenarioRun;
use super::validate::check_document;
use crate::Xoshiro256StarStar;
use crate::choice::{ChoiceError, ChoiceOracle, ChoicePoint, is_bernoulli_choice};
use crate::choice_log::ChoiceLog;
use crate::choice_replay::ReplayOracle;

/// Replays `log`, then decides naturally (as the plain generator does) and keeps counting choices.
#[derive(Debug, Clone)]
pub(crate) struct LogOracle {
    replay: ReplayOracle,
    len: usize,
    /// Choices made after the log was used up.
    beyond: usize,
}

impl LogOracle {
    pub(crate) fn new(log: ChoiceLog) -> Result<Self, ChoiceError> {
        let len = log.entries.len();
        Ok(Self {
            replay: ReplayOracle::new(log)?,
            len,
            beyond: 0,
        })
    }

    fn replaying(&self) -> bool {
        self.beyond == 0 && !self.replay.is_complete()
    }
}

impl ChoiceOracle for LogOracle {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        if self.replaying() {
            return self.replay.choose_bernoulli(point, p);
        }
        if p.is_nan() || p <= 0.0 {
            return Ok(false);
        }
        let draw = self.replay.generator().next_f64();
        if is_bernoulli_choice(p) {
            point.validate_bernoulli()?;
            self.beyond += 1;
        }
        Ok(draw < p)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        if self.replaying() {
            return self.replay.choose(point, natural);
        }
        point.validate(natural, self.choice_index())?;
        self.beyond += 1;
        Ok(natural)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self.replay.generator()
    }

    fn choice_index(&self) -> Option<usize> {
        self.replay.choice_index().map(|index| index + self.beyond)
    }

    /// Continues from choice `index`: inside the log, the replay resumes there; past it, natural choices go on.
    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        let within = index.min(self.len);
        self.replay.reposition(within)?;
        self.beyond = index - within;
        Ok(())
    }
}

/// The oracle a [`super::ScenarioRun`] owns.
#[derive(Debug, Clone)]
pub(crate) enum RunOracle {
    /// The plain generator: natural outcomes, no log, no count.
    Seeded(Xoshiro256StarStar),
    /// A replayed choice log.
    Replay(Box<LogOracle>),
}

impl RunOracle {
    fn inner(&mut self) -> &mut dyn ChoiceOracle {
        match self {
            Self::Seeded(g) => g,
            Self::Replay(r) => r.as_mut(),
        }
    }
}

impl ChoiceOracle for RunOracle {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        self.inner().choose_bernoulli(point, p)
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        self.inner().choose(point, natural)
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self.inner().generator()
    }

    fn choice_index(&self) -> Option<usize> {
        match self {
            Self::Seeded(g) => g.choice_index(),
            Self::Replay(r) => r.choice_index(),
        }
    }

    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        self.inner().reposition(index)
    }
}

impl ScenarioRun {
    /// Builds `document` to replay `log` (a counterexample's choice log): its decisions and draws come from the log,
    /// then, once it is used up, natural outcomes from the same generator, so the run can go on to its end and be
    /// scrubbed. `run.seed` is not used.
    ///
    /// # Errors
    /// [`ScenarioError::Invalid`] for the document; [`ScenarioError::Explore`] (`invalid_log`) for a log of another
    /// version or an all-zero generator state.
    pub fn replaying(
        document: ScenarioDocument,
        log: ChoiceLog,
        registry: &ScenarioRegistry,
    ) -> Result<Self, ScenarioError> {
        check_document(&document)?;
        let mut built = build(&document, registry)?;
        let oracle = LogOracle::new(log).map_err(|e| ScenarioError::Explore {
            kind: "invalid_log",
            message: e.to_string(),
        })?;
        built.oracle = RunOracle::Replay(Box::new(oracle));
        Ok(Self::from_built(document, built))
    }
}
