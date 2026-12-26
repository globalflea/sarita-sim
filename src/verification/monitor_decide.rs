// Copyright (c) 2026 the Sarita project authors

//! How a [`TraceMonitor`] records margins and decides its bounded formulas.

use super::evaluator::{Pass, TraceError, TraceEvaluator};
use super::monitor::{Status, TraceMonitor};
use super::robustness::RobustnessInterval;
use super::step::MonitorStep;
use super::verdict::{Scope, TraceSample, Verdict, Witness};

/// Swift compacts the buffer only once this many samples are settled (and they are more than half of it).
const COMPACT_AFTER: usize = 1_024;

/// What one bounded formula's evaluation of the buffer found.
enum Decision {
    /// Newly violated, with this witness.
    Violated(Witness),
    /// The first `count` open indices are settled as satisfied, with this least lower bound.
    Settled { count: usize, minimum: f64 },
}

impl<S> TraceMonitor<S> {
    pub(super) fn check_invariants(&mut self, index: usize, sample: &TraceSample<S>) -> bool {
        let mut violated = false;
        for (k, property) in self.invariants.iter().enumerate() {
            let margin = property.margin(&sample.state);
            let status = &mut self.state.invariant_status[k];
            let what = "invariant";
            let witness = record(
                margin,
                status,
                property.name(),
                what,
                property.unit(),
                index,
                sample,
            );
            violated = note(&mut self.state.first_violation, witness, property.name()) || violated;
        }
        violated
    }

    pub(super) fn check_steps(
        &mut self,
        index: usize,
        previous: &TraceSample<S>,
        step: &MonitorStep,
        sample: &TraceSample<S>,
    ) -> bool {
        let mut violated = false;
        for (k, property) in self.step_properties.iter().enumerate() {
            let margin = property.evaluate(&previous.state, step, &sample.state);
            let status = &mut self.state.step_status[k];
            let what = "step property";
            let witness = record(
                margin,
                status,
                property.name(),
                what,
                property.unit(),
                index,
                sample,
            );
            violated = note(&mut self.state.first_violation, witness, property.name()) || violated;
        }
        violated
    }

    /// The verdict of an invariant, step property or settled bounded formula.
    pub(super) fn verdict(status: &Status, decided: bool, pending: &str) -> Verdict {
        if let Some(witness) = &status.witness {
            return Verdict::Violated(witness.clone());
        }
        if !decided {
            return Verdict::Inconclusive {
                lower: f64::NEG_INFINITY,
                upper: f64::INFINITY,
                pending: pending.to_owned(),
            };
        }
        Verdict::Satisfied {
            margin: status.minimum,
            scope: Scope::WithinTrace,
        }
    }

    /// Decides every bounded index the buffer now settles; returns whether one was newly violated.
    pub(super) fn decide_bounded(&mut self) -> Result<bool, TraceError> {
        let mut violated = false;
        for k in 0..self.bounded_formulas.len() {
            if self.state.bounded_status[k].witness.is_some() {
                continue;
            }
            let start = self.state.undecided[k];
            let slice = &self.state.buffer[start - self.state.buffer_start..];
            let (name, formula) = &self.bounded_formulas[k];
            let mut pass = Pass::new(slice, None)?;
            let values = pass.values(formula);
            let decision = if let Some((j, property)) = pass.first_nan.clone() {
                // A NaN margin is a violation, as offline; Swift misses one that an "or" or "implies" masks.
                let sample = &slice[j];
                let global = start + j;
                Decision::Violated(Witness {
                    index: global,
                    time: sample.time,
                    explanation: format!(
                        "'{name}': property '{property}' is NaN at observation {global} (t={})",
                        sample.time.clock_string()
                    ),
                    margin: f64::NAN,
                    choice_index: sample.choice_index,
                })
            } else {
                let found = values
                    .iter()
                    .position(RobustnessInterval::is_definitely_violated)
                    .map(|bad| {
                        (
                            bad,
                            TraceEvaluator::new(None).evaluate(formula, &slice[bad..]),
                        )
                    })
                    .and_then(|(bad, verdict)| match verdict {
                        Ok(Verdict::Violated(w)) => Some(Ok((bad, w))),
                        Ok(_) => None,
                        Err(error) => Some(Err(error)),
                    })
                    .transpose()?;
                match found {
                    Some((bad, w)) => {
                        let global = start + bad;
                        Decision::Violated(Witness {
                            index: global + w.index,
                            time: w.time,
                            explanation: format!(
                                "'{name}' at observation {global}: {}",
                                w.explanation
                            ),
                            margin: w.margin,
                            choice_index: w.choice_index,
                        })
                    }
                    None => {
                        let settled = values.iter().take_while(|v| v.is_definitely_satisfied());
                        let (count, minimum) = settled.fold((0, f64::INFINITY), |(n, least), v| {
                            (n + 1, least.min(v.lower))
                        });
                        Decision::Settled { count, minimum }
                    }
                }
            };
            let name = name.clone();
            let status = &mut self.state.bounded_status[k];
            match decision {
                Decision::Violated(witness) => {
                    status.witness = Some(witness.clone());
                    violated =
                        note(&mut self.state.first_violation, Some(witness), &name) || violated;
                }
                Decision::Settled { count, minimum } => {
                    status.minimum = status.minimum.min(minimum);
                    self.state.undecided[k] += count;
                }
            }
        }
        self.compact();
        Ok(violated)
    }

    /// Drops the settled samples from the buffer once they are many and more than half of it.
    fn compact(&mut self) {
        let keep_from = self
            .state
            .undecided
            .iter()
            .copied()
            .min()
            .unwrap_or(self.state.observation_count);
        let settled = keep_from - self.state.buffer_start;
        if settled > COMPACT_AFTER && settled * 2 > self.state.buffer.len() {
            self.state.buffer.drain(..settled);
            self.state.buffer_start = keep_from;
        }
    }
}

/// Records `margin` for one property; returns the witness if this is that property's first violation.
fn record<S>(
    margin: f64,
    status: &mut Status,
    name: &str,
    what: &str,
    unit: Option<&str>,
    index: usize,
    sample: &TraceSample<S>,
) -> Option<Witness> {
    if margin >= 0.0 {
        status.minimum = status.minimum.min(margin);
        return None;
    }
    if status.witness.is_some() {
        return None;
    }
    let shown = if margin.is_nan() {
        "is NaN".to_owned()
    } else {
        let unit = unit.map(|unit| format!(" {unit}")).unwrap_or_default();
        format!("fails, margin {margin:?}{unit}")
    };
    let witness = Witness {
        index,
        time: sample.time,
        explanation: format!(
            "{what} '{name}' {shown} at observation {index} (t={})",
            sample.time.clock_string()
        ),
        margin,
        choice_index: sample.choice_index,
    };
    status.witness = Some(witness.clone());
    Some(witness)
}

/// Keeps `witness` as the first violation if it is; returns whether there was one.
fn note(first: &mut Option<(String, Witness)>, witness: Option<Witness>, name: &str) -> bool {
    let Some(witness) = witness else {
        return false;
    };
    if first.is_none() {
        *first = Some((name.to_owned(), witness));
    }
    true
}
