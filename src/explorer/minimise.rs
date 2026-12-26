// Copyright (c) 2026 the Sarita project authors

//! Delta debugging over a counterexample's deviations.

use super::counterexample::Counterexample;
use super::explore::Minimised;
use super::mode::KeyedOutcomes;
use super::oracle::ExploringOracle;
use super::report::ExplorerError;
use super::run::{RunRecord, execute};
use super::scenario::{Progress, Scenario};
use crate::choice::ChoicePoint;
use std::collections::BTreeMap;

/// A deviation as `((point, occurrence), outcome)`.
type Keyed = ((ChoicePoint, usize), usize);

/// One minimisation in progress.
pub(crate) struct Minimiser<'c, 'm, S: Scenario> {
    original: &'c Counterexample,
    scenario: &'m mut S,
    should_stop: &'m mut dyn FnMut(&Progress) -> bool,
    keyed: Vec<Keyed>,
    runs: usize,
}

/// What an attempt found.
enum Attempt<O> {
    /// The same property failed.
    Fails(RunRecord<O>),
    /// The run passed or failed another property.
    Passes,
    /// The stop check asked to stop before or during the run.
    Stopped,
}

impl<'c, 'm, S: Scenario> Minimiser<'c, 'm, S> {
    /// Maps each deviation to its point's occurrence in the log; fails if a deviation does not match its log entry.
    pub(crate) fn new(
        original: &'c Counterexample,
        scenario: &'m mut S,
        should_stop: &'m mut dyn FnMut(&Progress) -> bool,
    ) -> Result<Self, ExplorerError<S::Error>> {
        let entries = &original.log.entries;
        let mut keyed = Vec::with_capacity(original.deviations.len());
        for deviation in &original.deviations {
            let invalid = |what: &str| {
                ExplorerError::InvalidCounterexample(format!(
                    "deviation at choice {} {what}",
                    deviation.index
                ))
            };
            let entry = entries
                .get(deviation.index)
                .ok_or_else(|| invalid("is past the end of the log"))?;
            if entry.point != deviation.point || entry.outcome != deviation.outcome {
                return Err(invalid("does not match the log"));
            }
            let occurrence = entries
                .iter()
                .take(deviation.index)
                .filter(|e| e.point == deviation.point)
                .count();
            keyed.push(((deviation.point.clone(), occurrence), deviation.outcome));
        }
        Ok(Self {
            original,
            scenario,
            should_stop,
            keyed,
            runs: 0,
        })
    }

    fn attempt(&mut self, subset: &[Keyed]) -> Result<Attempt<S::Output>, ExplorerError<S::Error>> {
        let progress = Progress {
            runs: 0,
            minimisation_runs: self.runs,
        };
        if (self.should_stop)(&progress) {
            return Ok(Attempt::Stopped);
        }
        let forced: KeyedOutcomes = subset.iter().cloned().collect::<BTreeMap<_, _>>();
        let seed = self.original.seed;
        let oracle = ExploringOracle::keyed(seed, forced);
        let should_stop = &mut *self.should_stop;
        let mut interrupt = || should_stop(&progress);
        let schedule = self.original.schedule;
        let Some(record) = execute(&mut *self.scenario, oracle, seed, schedule, &mut interrupt)?
        else {
            return Ok(Attempt::Stopped);
        };
        self.runs += 1;
        let same = record
            .failure
            .as_ref()
            .is_some_and(|f| f.property == self.original.failure.property);
        Ok(if same {
            Attempt::Fails(record)
        } else {
            Attempt::Passes
        })
    }

    fn finish(&self, record: &RunRecord<S::Output>, minimal: bool) -> Minimised {
        let mut counterexample = record
            .counterexample(self.original.schedule)
            .unwrap_or_else(|| self.original.clone());
        counterexample.minimal = minimal;
        Minimised {
            counterexample,
            runs: self.runs,
        }
    }

    fn unchanged(&self) -> Minimised {
        let mut counterexample = self.original.clone();
        counterexample.minimal = false;
        Minimised {
            counterexample,
            runs: self.runs,
        }
    }

    /// ddmin: the natural run first, then the full set, then subsets and complements at rising granularity.
    pub(crate) fn run(mut self) -> Result<Minimised, ExplorerError<S::Error>> {
        match self.attempt(&[])? {
            Attempt::Fails(natural) => return Ok(self.finish(&natural, true)),
            Attempt::Stopped => return Ok(self.unchanged()),
            Attempt::Passes => {}
        }
        let mut current = self.keyed.clone();
        let mut best = match self.attempt(&current)? {
            Attempt::Fails(record) => record,
            Attempt::Passes | Attempt::Stopped => return Ok(self.unchanged()),
        };
        let mut granularity = 2;
        'reduce: while current.len() >= 2 {
            let chunks = split(&current, granularity);
            for chunk in &chunks {
                match self.attempt(chunk)? {
                    Attempt::Fails(record) => {
                        (current, best, granularity) = (chunk.clone(), record, 2);
                        continue 'reduce;
                    }
                    Attempt::Stopped => return Ok(self.finish(&best, false)),
                    Attempt::Passes => {}
                }
            }
            if chunks.len() > 2 {
                for skip in 0..chunks.len() {
                    let complement: Vec<Keyed> = chunks
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != skip)
                        .flat_map(|(_, chunk)| chunk.iter().cloned())
                        .collect();
                    match self.attempt(&complement)? {
                        Attempt::Fails(record) => {
                            let coarser = granularity.saturating_sub(1).max(2);
                            (current, best, granularity) = (complement, record, coarser);
                            continue 'reduce;
                        }
                        Attempt::Stopped => return Ok(self.finish(&best, false)),
                        Attempt::Passes => {}
                    }
                }
            }
            if granularity >= current.len() {
                break;
            }
            granularity = granularity.saturating_mul(2).min(current.len());
        }
        Ok(self.finish(&best, true))
    }
}

/// `items` in `n` contiguous chunks of near-equal size, empty ones dropped.
fn split(items: &[Keyed], n: usize) -> Vec<Vec<Keyed>> {
    let n = n.clamp(1, items.len().max(1));
    let mut chunks = Vec::with_capacity(n);
    let mut rest = items;
    for k in 0..n {
        let size = rest.len() / (n - k);
        let (chunk, tail) = rest.split_at(size.min(rest.len()));
        if !chunk.is_empty() {
            chunks.push(chunk.to_vec());
        }
        rest = tail;
    }
    chunks
}
