// Copyright (c) 2026 the Sarita project authors

//! Offline three-valued evaluation of a temporal formula over a finite trace.

use super::formula::TemporalFormula;
use super::robustness::{RobustnessInterval, SlidingIntervalExtreme};
use super::verdict::{Scope, TraceSample, Verdict, Witness};
use crate::time::VirtualTime;
use thiserror::Error;

/// Errors raised by [`TraceEvaluator`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TraceError {
    /// Sample `index` is earlier than the one before it: sort the trace first (the evaluator never guesses).
    #[error(
        "unsorted trace: sample {index} at {time} is earlier than the one before it at {previous}"
    )]
    UnsortedTrace {
        /// The offending sample.
        index: usize,
        /// Its time.
        time: VirtualTime,
        /// The time of the sample before it.
        previous: VirtualTime,
    },
}

/// Evaluates a [`TemporalFormula`] over a finite trace.
///
/// One backward pass per subformula, O(|φ|·n): untimed operators by their recurrences, timed windows by a sliding
/// minimum or maximum. Timestamps must not decrease. The verdict comes from the formula's robustness at the first
/// sample. An empty trace is inconclusive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TraceEvaluator {
    /// The trace holds every sample with a timestamp before the horizon (for example the time a recording
    /// stopped), so a window ending before it is closed even if no later sample exists. `None`: the last sample's
    /// time.
    pub horizon: Option<VirtualTime>,
}

impl TraceEvaluator {
    /// An evaluator for traces observed up to `horizon`.
    #[must_use]
    pub fn new(horizon: Option<VirtualTime>) -> Self {
        Self { horizon }
    }

    /// The verdict for `formula` at the first sample of `trace`.
    pub fn evaluate<S>(
        &self,
        formula: &TemporalFormula<S>,
        trace: &[TraceSample<S>],
    ) -> Result<Verdict, TraceError> {
        if trace.is_empty() {
            return Ok(Verdict::Inconclusive {
                lower: f64::NEG_INFINITY,
                upper: f64::INFINITY,
                pending: "empty trace: nothing observed".to_owned(),
            });
        }
        let mut pass = Pass::new(trace, self.horizon)?;
        let Some(root) = pass.values(formula).first().copied() else {
            return self.evaluate(formula, &[]);
        };
        if let Some((index, property)) = pass.first_nan.clone() {
            let sample = &trace[index];
            return Ok(Verdict::Violated(Witness {
                index,
                time: sample.time,
                explanation: format!(
                    "property '{property}' is NaN at sample {index} (t={})",
                    sample.time.clock_string()
                ),
                margin: f64::NAN,
                choice_index: sample.choice_index,
            }));
        }
        if root.is_definitely_satisfied() {
            return Ok(Verdict::Satisfied {
                margin: root.lower,
                scope: Scope::AnyExtension,
            });
        }
        if root.is_definitely_violated() {
            let (index, explanation) = pass.locate_violation(formula, 0);
            let sample = &trace[index];
            return Ok(Verdict::Violated(Witness {
                index,
                time: sample.time,
                explanation,
                margin: root.upper,
                choice_index: sample.choice_index,
            }));
        }
        if root.presumed >= 0.0 {
            return Ok(Verdict::Satisfied {
                margin: root.presumed,
                scope: Scope::WithinTrace,
            });
        }
        Ok(Verdict::Inconclusive {
            lower: root.lower,
            upper: root.upper,
            pending: pass.locate_pending(formula, 0),
        })
    }

    /// The robustness interval of `formula` at every sample of `trace`.
    pub fn robustness<S>(
        &self,
        formula: &TemporalFormula<S>,
        trace: &[TraceSample<S>],
    ) -> Result<Vec<RobustnessInterval>, TraceError> {
        if trace.is_empty() {
            return Ok(Vec::new());
        }
        Ok(Pass::new(trace, self.horizon)?.values(formula))
    }
}

/// One evaluation over one non-empty trace.
pub(super) struct Pass<'a, S> {
    pub(super) trace: &'a [TraceSample<S>],
    /// Sample times in ticks, non-decreasing.
    pub(super) times: Vec<u64>,
    /// A window `[t, t + d]` is closed when `t + d < closes_before` (a later sample or the horizon).
    closes_before: u64,
    /// The earliest sample where a property was not a number, and that property's name.
    pub(super) first_nan: Option<(usize, String)>,
}

impl<'a, S> Pass<'a, S> {
    pub(super) fn new(
        trace: &'a [TraceSample<S>],
        horizon: Option<VirtualTime>,
    ) -> Result<Self, TraceError> {
        let mut times: Vec<u64> = Vec::with_capacity(trace.len());
        for (index, sample) in trace.iter().enumerate() {
            if let Some(&previous) = times.last()
                && sample.time.ticks() < previous
            {
                return Err(TraceError::UnsortedTrace {
                    index,
                    time: sample.time,
                    previous: VirtualTime::from_ticks(previous),
                });
            }
            times.push(sample.time.ticks());
        }
        let last = times.last().copied().unwrap_or(0);
        let closes_before = last.max(horizon.map_or(0, |h| h.ticks()));
        Ok(Self {
            trace,
            times,
            closes_before,
            first_nan: None,
        })
    }

    pub(super) fn count(&self) -> usize {
        self.trace.len()
    }

    /// `t + d` at sample `i`, saturating.
    pub(super) fn window_end(&self, i: usize, d: VirtualTime) -> u64 {
        self.times[i].saturating_add(d.ticks())
    }

    pub(super) fn values(&mut self, formula: &TemporalFormula<S>) -> Vec<RobustnessInterval> {
        use RobustnessInterval as R;
        match formula {
            TemporalFormula::Atom(property) => {
                let mut out = Vec::with_capacity(self.count());
                for (i, sample) in self.trace.iter().enumerate() {
                    let mut margin = property.margin(&sample.state);
                    if margin.is_nan() {
                        if self.first_nan.as_ref().is_none_or(|(first, _)| *first > i) {
                            self.first_nan = Some((i, property.name().to_owned()));
                        }
                        margin = f64::NEG_INFINITY;
                    }
                    out.push(R::exact(margin));
                }
                out
            }
            TemporalFormula::Not(f) => self.values(f).into_iter().map(R::negated).collect(),
            TemporalFormula::And(l, r) => self.zip(l, r, R::min),
            TemporalFormula::Or(l, r) => self.zip(l, r, R::max),
            TemporalFormula::Implies(l, r) => self.zip(l, r, |a, b| a.negated().max(b)),
            TemporalFormula::Next(f) => Self::shifted(self.values(f), R::UNKNOWN_STRONG),
            TemporalFormula::WeakNext(f) => Self::shifted(self.values(f), R::UNKNOWN_WEAK),
            TemporalFormula::Always(f) => Self::scan(&self.values(f), R::UNKNOWN_WEAK, R::min),
            TemporalFormula::Eventually(f) => {
                Self::scan(&self.values(f), R::UNKNOWN_STRONG, R::max)
            }
            TemporalFormula::Until(l, r) => {
                Self::until(&self.values(l), &self.values(r), R::UNKNOWN_STRONG)
            }
            TemporalFormula::WeakUntil(l, r) => {
                Self::until(&self.values(l), &self.values(r), R::UNKNOWN_WEAK)
            }
            TemporalFormula::AlwaysWithin(d, f) => {
                let child = self.values(f);
                self.window(*d, &child, false)
            }
            TemporalFormula::EventuallyWithin(d, f) => {
                let child = self.values(f);
                self.window(*d, &child, true)
            }
        }
    }

    fn zip(
        &mut self,
        l: &TemporalFormula<S>,
        r: &TemporalFormula<S>,
        combine: impl Fn(RobustnessInterval, RobustnessInterval) -> RobustnessInterval,
    ) -> Vec<RobustnessInterval> {
        let left = self.values(l);
        let right = self.values(r);
        left.into_iter()
            .zip(right)
            .map(|(a, b)| combine(a, b))
            .collect()
    }

    /// The child's value at the next sample, with `end` after the last one.
    fn shifted(
        mut child: Vec<RobustnessInterval>,
        end: RobustnessInterval,
    ) -> Vec<RobustnessInterval> {
        if !child.is_empty() {
            child.remove(0);
        }
        child.push(end);
        child
    }

    /// `out[i] = combine(child[i], out[i + 1])`, with `end` past the last sample.
    fn scan(
        child: &[RobustnessInterval],
        end: RobustnessInterval,
        combine: impl Fn(RobustnessInterval, RobustnessInterval) -> RobustnessInterval,
    ) -> Vec<RobustnessInterval> {
        let mut out = child.to_vec();
        let mut next = end;
        for (slot, value) in out.iter_mut().zip(child).rev() {
            next = combine(*value, next);
            *slot = next;
        }
        out
    }

    fn until(
        l: &[RobustnessInterval],
        r: &[RobustnessInterval],
        end: RobustnessInterval,
    ) -> Vec<RobustnessInterval> {
        let mut out = r.to_vec();
        let mut next = end;
        for (slot, (left, right)) in out.iter_mut().zip(l.iter().zip(r)).rev() {
            next = right.max(left.min(next));
            *slot = next;
        }
        out
    }

    /// Sliding maximum (`eventually`) or minimum over `[t, t + d]`; an unclosed window adds the unknown future.
    fn window(
        &self,
        d: VirtualTime,
        child: &[RobustnessInterval],
        eventually: bool,
    ) -> Vec<RobustnessInterval> {
        let mut out = child.to_vec();
        let mut extreme = SlidingIntervalExtreme::new(eventually);
        let mut high = child.len().saturating_sub(1);
        for i in (0..child.len()).rev() {
            extreme.push(i, child[i]);
            let end = self.window_end(i, d);
            // `times[i] <= end`, so this stops at `i` at the latest.
            while high > i && self.times[high] > end {
                high -= 1;
            }
            extreme.evict_above(high);
            let observed = extreme.extreme().unwrap_or(child[i]);
            out[i] = if end < self.closes_before {
                observed
            } else if eventually {
                observed.max(RobustnessInterval::UNKNOWN_STRONG)
            } else {
                observed.min(RobustnessInterval::UNKNOWN_WEAK)
            };
        }
        out
    }
}
