// Copyright (c) 2026 the Sarita project authors

//! One run of a scenario under an exploring oracle, with the oracle's checks turned into explorer errors.

use super::counterexample::{Counterexample, ExploredChoice, deviations_in, log_of};
use super::oracle::ExploringOracle;
use super::report::ExplorerError;
use super::scenario::{Failure, Scenario};
use crate::choice::ChoiceError;
use crate::choice_log::RngSnapshot;
use sarita_core::algorithms::Xoshiro256StarStar;

/// What one run produced.
pub(crate) struct RunRecord<O> {
    pub(crate) seed: u64,
    pub(crate) choices: Vec<ExploredChoice>,
    pub(crate) failure: Option<Failure>,
    pub(crate) output: O,
    pub(crate) replay_complete: bool,
}

impl<O> RunRecord<O> {
    /// The counterexample of this run, numbered `schedule`, if it failed.
    pub(crate) fn counterexample(&self, schedule: usize) -> Option<Counterexample> {
        let failure = self.failure.clone()?;
        let initial = RngSnapshot::of(&Xoshiro256StarStar::new(self.seed));
        Some(Counterexample {
            seed: self.seed,
            schedule,
            deviations: deviations_in(&self.choices),
            log: log_of(Some(self.seed), initial, &self.choices),
            failure,
            minimal: false,
        })
    }
}

/// Runs `scenario` once with `oracle`, asking `interrupt` between the slices of a long run; `Ok(None)` when it
/// stopped the run. The oracle's own record of an error comes first (the scenario may have wrapped or ignored it),
/// then the scenario's error, then a scheduled deviation the run never reached.
pub(crate) fn execute<S: Scenario>(
    scenario: &mut S,
    mut oracle: ExploringOracle,
    seed: u64,
    schedule: usize,
    interrupt: &mut dyn FnMut() -> bool,
) -> Result<Option<RunRecord<S::Output>>, ExplorerError<S::Error>> {
    let result = scenario.run_interruptible(&mut oracle, interrupt);
    if let Some(fault) = oracle.fault() {
        return Err(match fault {
            ChoiceError::ScheduleDiverged { index, detail } => ExplorerError::Nondeterministic {
                schedule,
                index: *index,
                detail: detail.clone(),
            },
            other => ExplorerError::Choice {
                schedule,
                error: other.clone(),
            },
        });
    }
    let Some(run) = result.map_err(|error| ExplorerError::Scenario { schedule, error })? else {
        return Ok(None);
    };
    if let Some(index) = oracle.unreached_deviation() {
        return Err(ExplorerError::Nondeterministic {
            schedule,
            index,
            detail: format!(
                "the run made {} choices; the parent run reached choice {index}",
                oracle.choices().len()
            ),
        });
    }
    let replay_complete = oracle.replay_is_complete();
    Ok(Some(RunRecord {
        seed,
        choices: oracle.into_choices(),
        failure: run.failure,
        output: run.output,
        replay_complete,
    }))
}
