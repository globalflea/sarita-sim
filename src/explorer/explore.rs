// Copyright (c) 2026 the Sarita project authors

//! The explorer's entry points: explore, minimise, replay.

use super::counterexample::Counterexample;
use super::minimise::Minimiser;
use super::options::ScheduleExplorer;
use super::oracle::ExploringOracle;
use super::report::{ExplorationReport, ExplorerError};
use super::run::execute;
use super::scenario::{Failure, Progress, Scenario};
use super::search::Search;

/// A minimised counterexample and the runs spent on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Minimised {
    /// The result: a failing schedule, `minimal` when minimisation finished.
    pub counterexample: Counterexample,
    /// Runs made while minimising.
    pub runs: usize,
}

/// A replayed counterexample's run.
#[derive(Debug, Clone, PartialEq)]
pub struct Replayed<O> {
    /// What the run handed back.
    pub output: O,
    /// Its failure (equal to the counterexample's).
    pub failure: Failure,
}

impl ScheduleExplorer {
    /// Explores `scenario` and reports what was covered and found.
    pub fn explore<S: Scenario>(
        &self,
        scenario: &mut S,
    ) -> Result<ExplorationReport, ExplorerError<S::Error>> {
        self.explore_until(scenario, &mut |_| false)
    }

    /// Explores `scenario`, asking `should_stop` before every run (search and minimisation), and between the slices
    /// of a long run ([`Scenario::run_interruptible`]; the abandoned run is not counted). When it returns
    /// `true` the search ends with what it has: the report is then not complete, and a counterexample whose
    /// minimisation was stopped is still a failing schedule, marked not `minimal`. This is how to apply a time
    /// limit: the kernel never reads the clock, the caller's check may.
    pub fn explore_until<S: Scenario>(
        &self,
        scenario: &mut S,
        should_stop: &mut dyn FnMut(&Progress) -> bool,
    ) -> Result<ExplorationReport, ExplorerError<S::Error>> {
        self.validate()?;
        let mut search = Search::new(self, scenario, should_stop);
        search.run()?;
        let found = std::mem::take(&mut search.counterexamples);
        let runs = search.runs;
        let mut counterexamples = Vec::with_capacity(found.len());
        let mut minimisation_runs = 0;
        for counterexample in found {
            if !self.minimise {
                counterexamples.push(counterexample);
                continue;
            }
            let (scenario, should_stop) = search.parts();
            let mut check = |progress: &Progress| {
                should_stop(&Progress {
                    runs,
                    minimisation_runs: minimisation_runs + progress.minimisation_runs,
                })
            };
            let shrunk = Minimiser::new(&counterexample, scenario, &mut check)?.run()?;
            minimisation_runs += shrunk.runs;
            counterexamples.push(shrunk.counterexample);
        }
        Ok(search.report(counterexamples, minimisation_runs))
    }

    /// Shrinks `counterexample` by delta debugging over its deviations (Zeller's ddmin) while the same property
    /// still fails. Deviations are matched by `(point, occurrence of that point)` rather than by index, so
    /// dropping one that changes how many choices come before another does not move that one to another site.
    /// The result is a failing schedule, re-run and reported with that run's deviations and log, keeping the
    /// original's schedule number; it is `minimal` (no single deviation can be removed) unless `should_stop`
    /// stopped the work or the original did not fail again under occurrence matching (then it is returned as is).
    pub fn minimise<S: Scenario>(
        counterexample: &Counterexample,
        scenario: &mut S,
        should_stop: &mut dyn FnMut(&Progress) -> bool,
    ) -> Result<Minimised, ExplorerError<S::Error>> {
        Minimiser::new(counterexample, scenario, should_stop)?.run()
    }

    /// Re-runs `counterexample` from its log and checks that the run fails with the same failure (property, time
    /// and description) and uses the whole log. Returns the run's output and failure.
    pub fn replay<S: Scenario>(
        counterexample: &Counterexample,
        scenario: &mut S,
    ) -> Result<Replayed<S::Output>, ExplorerError<S::Error>> {
        let schedule = counterexample.schedule;
        let oracle = ExploringOracle::replaying(counterexample.log.clone())
            .map_err(|error| ExplorerError::Choice { schedule, error })?;
        let Some(record) = execute(scenario, oracle, counterexample.seed, schedule, &mut || {
            false
        })?
        else {
            return Err(mismatch(
                &counterexample.failure,
                "an interrupted run".to_owned(),
            ));
        };
        let expected = &counterexample.failure;
        let Some(failure) = record.failure else {
            return Err(mismatch(expected, "no failure".to_owned()));
        };
        if failure != *expected {
            return Err(mismatch(expected, format!("{failure:?}")));
        }
        if !record.replay_complete {
            return Err(ExplorerError::ReplayMismatch {
                expected: format!(
                    "all {} logged choices replayed",
                    counterexample.log.entries.len()
                ),
                actual: format!("the run stopped after {} choices", record.choices.len()),
            });
        }
        Ok(Replayed {
            output: record.output,
            failure,
        })
    }
}

fn mismatch<E>(expected: &Failure, actual: String) -> ExplorerError<E> {
    ExplorerError::ReplayMismatch {
        expected: format!("{expected:?}"),
        actual,
    }
}
