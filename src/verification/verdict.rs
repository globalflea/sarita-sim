// Copyright (c) 2026 the Sarita project authors

//! Trace samples, witnesses and three-valued verdicts.

use crate::time::VirtualTime;

/// One sample of a trace.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceSample<S> {
    /// When the sample was taken.
    pub time: VirtualTime,
    /// The state observed.
    pub state: S,
    /// The run's choice index when the sample was taken, so a witness can be replayed from a choice-log prefix.
    pub choice_index: Option<usize>,
}

impl<S> TraceSample<S> {
    /// A sample of `state` at `time`.
    pub fn new(time: VirtualTime, state: S) -> Self {
        Self {
            time,
            state,
            choice_index: None,
        }
    }
}

/// Where and why a property failed. The state is `trace[index].state`.
#[derive(Debug, Clone, PartialEq)]
pub struct Witness {
    /// Index of the sample where the failure shows.
    pub index: usize,
    /// The time of that sample.
    pub time: VirtualTime,
    /// What failed there.
    pub explanation: String,
    /// How badly the property fails: the formula's robustness (negative), or NaN for a property that returned NaN.
    pub margin: f64,
    /// Choices made up to this sample, when the run counted them.
    pub choice_index: Option<usize>,
}

impl Witness {
    /// The state at the witness: `trace[index].state` of the trace the verdict was computed on (Swift's
    /// `Witness.state`, which Rust keeps out of the witness so that `Witness` and `Verdict` stay free of the state
    /// type). `None` if `trace` is shorter than the witness index, i.e. another trace. For a
    /// [`super::TraceMonitor`]'s first violation use [`super::TraceMonitor::first_violation_state`].
    #[must_use]
    pub fn state_in<'a, S>(&self, trace: &'a [TraceSample<S>]) -> Option<&'a S> {
        trace.get(self.index).map(|sample| &sample.state)
    }
}

/// How far a "satisfied" verdict reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// No extension of the trace can change it.
    AnyExtension,
    /// Not violated within the trace: a weak operator held over the samples observed; later samples could still
    /// violate it.
    WithinTrace,
}

/// A three-valued verdict.
///
/// Sound: `Violated` and `Satisfied` with [`Scope::AnyExtension`] hold for every extension of the trace. Not
/// complete: a verdict every extension would settle the same way can still come out `Inconclusive`, because
/// subformulas are bounded independently.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// The formula holds, with this margin and reach.
    Satisfied {
        /// The robustness.
        margin: f64,
        /// How far the verdict reaches.
        scope: Scope,
    },
    /// The formula fails; the witness says where and why.
    Violated(Witness),
    /// The answer depends on samples not observed.
    Inconclusive {
        /// The least robustness over all extensions.
        lower: f64,
        /// The greatest robustness over all extensions.
        upper: f64,
        /// The open obligation, e.g. "deadline 00:00:05.000 after t=00:00:09.200 not observed …".
        pending: String,
    },
}

impl Verdict {
    /// Whether the formula holds.
    #[must_use]
    pub fn is_satisfied(&self) -> bool {
        matches!(self, Self::Satisfied { .. })
    }

    /// Whether the formula fails.
    #[must_use]
    pub fn is_violated(&self) -> bool {
        matches!(self, Self::Violated(_))
    }

    /// Whether the answer is open.
    #[must_use]
    pub fn is_inconclusive(&self) -> bool {
        matches!(self, Self::Inconclusive { .. })
    }

    /// The witness of a violation.
    #[must_use]
    pub fn witness(&self) -> Option<&Witness> {
        match self {
            Self::Violated(witness) => Some(witness),
            _ => None,
        }
    }
}
