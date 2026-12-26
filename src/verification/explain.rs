// Copyright (c) 2026 the Sarita project authors

//! Explaining a verdict: where a definite violation shows, and which obligation keeps a verdict open.
//!
//! Each step evaluates the subformula it descends into again (O(|φ|·n) per level), so explanations cost nothing
//! on a satisfied trace.

use super::evaluator::Pass;
use super::formula::TemporalFormula;
use super::robustness::RobustnessInterval;

impl<S> Pass<'_, S> {
    fn time(&self, i: usize) -> String {
        self.trace[i].time.clock_string()
    }

    /// The first sample from `i` on, within `end` when given, where `values` passes `test`.
    fn first_from(
        &self,
        i: usize,
        end: Option<u64>,
        values: &[RobustnessInterval],
        test: impl Fn(&RobustnessInterval) -> bool,
    ) -> Option<usize> {
        (i..self.count()).find(|&j| end.is_none_or(|end| self.times[j] <= end) && test(&values[j]))
    }

    /// The sample where `formula`, definitely violated at `i`, shows its failure, and why.
    pub(super) fn locate_violation(
        &mut self,
        formula: &TemporalFormula<S>,
        i: usize,
    ) -> (usize, String) {
        match formula {
            TemporalFormula::Atom(property) => {
                let margin = property.margin(&self.trace[i].state);
                let unit = property
                    .unit()
                    .map(|unit| format!(" {unit}"))
                    .unwrap_or_default();
                let shown = if margin.is_finite() {
                    format!(", margin {margin}{unit}")
                } else {
                    String::new()
                };
                (
                    i,
                    format!(
                        "'{}' fails at sample {i} (t={}{shown})",
                        property.name(),
                        self.time(i)
                    ),
                )
            }
            TemporalFormula::Always(f) => {
                let values = self.values(f);
                let j = self
                    .first_from(i, None, &values, RobustnessInterval::is_definitely_violated)
                    .unwrap_or(i);
                self.locate_violation(f, j)
            }
            TemporalFormula::AlwaysWithin(d, f) => {
                let values = self.values(f);
                let end = self.window_end(i, *d);
                let j = self.first_from(
                    i,
                    Some(end),
                    &values,
                    RobustnessInterval::is_definitely_violated,
                );
                self.locate_violation(f, j.unwrap_or(i))
            }
            TemporalFormula::EventuallyWithin(d, f) => {
                let until = self.trace[i].time.saturating_add(*d).clock_string();
                (
                    i,
                    format!("no sample in [{}, {until}] satisfies '{f}'", self.time(i)),
                )
            }
            TemporalFormula::And(l, r) => {
                if self.values(l)[i].is_definitely_violated() {
                    self.locate_violation(l, i)
                } else {
                    self.locate_violation(r, i)
                }
            }
            TemporalFormula::Implies(_, r) => self.locate_violation(r, i),
            TemporalFormula::Next(f) | TemporalFormula::WeakNext(f) => {
                self.locate_violation(f, (i + 1).min(self.count() - 1))
            }
            TemporalFormula::Until(l, r) | TemporalFormula::WeakUntil(l, r) => {
                let values = self.values(l);
                let j = self
                    .first_from(i, None, &values, RobustnessInterval::is_definitely_violated)
                    .unwrap_or(i);
                (
                    j,
                    format!(
                        "'{l}' fails at sample {j} (t={}) before '{r}' holds",
                        self.time(j)
                    ),
                )
            }
            TemporalFormula::Not(_) | TemporalFormula::Or(..) | TemporalFormula::Eventually(_) => (
                i,
                format!("'{formula}' is violated at sample {i} (t={})", self.time(i)),
            ),
        }
    }

    /// The open obligation that keeps `formula` (presumed false at `i`, not definitely) inconclusive.
    pub(super) fn locate_pending(&mut self, formula: &TemporalFormula<S>, i: usize) -> String {
        let last = self.time(self.count() - 1);
        let presumed_open = |value: &RobustnessInterval| value.is_open() && value.presumed < 0.0;
        match formula {
            TemporalFormula::Always(f) => {
                let values = self.values(f);
                if let Some(j) = self.first_from(i, None, &values, presumed_open) {
                    return self.locate_pending(f, j);
                }
            }
            TemporalFormula::AlwaysWithin(d, f) => {
                let values = self.values(f);
                let end = self.window_end(i, *d);
                if let Some(j) = self.first_from(i, Some(end), &values, presumed_open) {
                    return self.locate_pending(f, j);
                }
            }
            TemporalFormula::Eventually(f) => {
                return format!("'{f}' not observed by the end of the trace (t={last})");
            }
            TemporalFormula::EventuallyWithin(d, f) => {
                return format!(
                    "deadline {} after t={} not observed for '{f}' (trace ends at t={last})",
                    d.clock_string(),
                    self.time(i)
                );
            }
            TemporalFormula::Until(_, r) => {
                return format!("'{r}' not observed by the end of the trace (t={last})");
            }
            TemporalFormula::Next(f) | TemporalFormula::WeakNext(f) => {
                if i + 1 >= self.count() {
                    return format!("no sample after t={} for '{f}'", self.time(i));
                }
                return self.locate_pending(f, i + 1);
            }
            TemporalFormula::And(l, r) => {
                let side = if presumed_open(&self.values(l)[i]) {
                    l
                } else {
                    r
                };
                return self.locate_pending(side, i);
            }
            TemporalFormula::Or(l, r) => {
                let side = if self.values(l)[i].is_open() { l } else { r };
                return self.locate_pending(side, i);
            }
            TemporalFormula::Implies(l, r) => {
                if presumed_open(&self.values(r)[i]) {
                    return self.locate_pending(r, i);
                }
                return format!("'¬({l})' at sample {i} depends on samples after t={last}");
            }
            TemporalFormula::Atom(_) | TemporalFormula::Not(_) | TemporalFormula::WeakUntil(..) => {
            }
        }
        format!("'{formula}' at sample {i} depends on samples after t={last}")
    }
}
