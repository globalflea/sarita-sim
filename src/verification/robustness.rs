// Copyright (c) 2026 the Sarita project authors

//! Three-valued robustness of a formula at one sample.

use std::collections::VecDeque;

/// The robustness of a formula at one sample of a finite trace, with the future after the trace unknown.
///
/// - `lower` and `upper` bound the robustness over **every** possible extension of the trace (including none): an
///   unknown sample contributes `[−∞, +∞]`. Sound, not complete.
/// - `presumed` is the robustness if the trace ends here, with strong operators failing (−∞) and weak ones holding
///   (+∞) for the missing part. It always lies in `[lower, upper]`.
///
/// Negation maps `[lo, p, hi]` to `[−hi, −p, −lo]`; "and" and "or" are component-wise min and max. A margin of
/// exactly 0 holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RobustnessInterval {
    /// The least robustness over all extensions.
    pub lower: f64,
    /// The robustness if the trace ends here.
    pub presumed: f64,
    /// The greatest robustness over all extensions.
    pub upper: f64,
}

impl RobustnessInterval {
    /// A missing sample under a strong operator: anything is possible, and the trace ending here is a failure.
    pub const UNKNOWN_STRONG: Self = Self {
        lower: f64::NEG_INFINITY,
        presumed: f64::NEG_INFINITY,
        upper: f64::INFINITY,
    };
    /// A missing sample under a weak operator: anything is possible, and the trace ending here is no failure.
    pub const UNKNOWN_WEAK: Self = Self {
        lower: f64::NEG_INFINITY,
        presumed: f64::INFINITY,
        upper: f64::INFINITY,
    };

    /// A known margin.
    #[must_use]
    pub fn exact(margin: f64) -> Self {
        Self {
            lower: margin,
            presumed: margin,
            upper: margin,
        }
    }

    /// Holds on every extension of the trace.
    #[must_use]
    pub fn is_definitely_satisfied(&self) -> bool {
        self.lower >= 0.0
    }

    /// Fails on every extension of the trace.
    #[must_use]
    pub fn is_definitely_violated(&self) -> bool {
        self.upper < 0.0
    }

    /// Neither: the verdict depends on samples not observed.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.is_definitely_satisfied() && !self.is_definitely_violated()
    }

    /// The interval of the negated formula.
    #[must_use]
    pub fn negated(self) -> Self {
        Self {
            lower: -self.upper,
            presumed: -self.presumed,
            upper: -self.lower,
        }
    }

    /// Component-wise minimum ("and").
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        Self {
            lower: self.lower.min(other.lower),
            presumed: self.presumed.min(other.presumed),
            upper: self.upper.min(other.upper),
        }
    }

    /// Component-wise maximum ("or").
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self {
            lower: self.lower.max(other.lower),
            presumed: self.presumed.max(other.presumed),
            upper: self.upper.max(other.upper),
        }
    }
}

/// Sliding minimum or maximum over a window whose two ends move the same way (a monotonic deque, amortised O(1)
/// per push and evict). The evaluator runs it backwards over a trace: it pushes sample `i` (the new low end) and
/// evicts indices past the window's high end, which only moves down as `i` does. Public as
/// [`SlidingWindow`](super::SlidingWindow).
#[derive(Debug, Clone)]
pub(super) struct SlidingExtreme {
    keeps_maximum: bool,
    candidates: VecDeque<(usize, f64)>,
}

impl SlidingExtreme {
    pub(super) fn new(keeps_maximum: bool) -> Self {
        Self {
            keeps_maximum,
            candidates: VecDeque::new(),
        }
    }

    pub(super) fn push(&mut self, index: usize, value: f64) {
        while let Some(&(_, last)) = self.candidates.back() {
            let dominated = if self.keeps_maximum {
                last <= value
            } else {
                last >= value
            };
            if !dominated {
                break;
            }
            self.candidates.pop_back();
        }
        self.candidates.push_back((index, value));
    }

    pub(super) fn evict_above(&mut self, bound: usize) {
        while self
            .candidates
            .front()
            .is_some_and(|&(index, _)| index > bound)
        {
            self.candidates.pop_front();
        }
    }

    pub(super) fn extreme(&self) -> Option<f64> {
        self.candidates.front().map(|&(_, value)| value)
    }

    pub(super) fn keeps_maximum(&self) -> bool {
        self.keeps_maximum
    }

    pub(super) fn len(&self) -> usize {
        self.candidates.len()
    }
}

/// Three sliding extremes, one per component of a [`RobustnessInterval`].
pub(super) struct SlidingIntervalExtreme {
    lower: SlidingExtreme,
    presumed: SlidingExtreme,
    upper: SlidingExtreme,
}

impl SlidingIntervalExtreme {
    pub(super) fn new(keeps_maximum: bool) -> Self {
        Self {
            lower: SlidingExtreme::new(keeps_maximum),
            presumed: SlidingExtreme::new(keeps_maximum),
            upper: SlidingExtreme::new(keeps_maximum),
        }
    }

    pub(super) fn push(&mut self, index: usize, value: RobustnessInterval) {
        self.lower.push(index, value.lower);
        self.presumed.push(index, value.presumed);
        self.upper.push(index, value.upper);
    }

    pub(super) fn evict_above(&mut self, bound: usize) {
        self.lower.evict_above(bound);
        self.presumed.evict_above(bound);
        self.upper.evict_above(bound);
    }

    /// The component-wise extreme, or `None` for an empty window.
    pub(super) fn extreme(&self) -> Option<RobustnessInterval> {
        Some(RobustnessInterval {
            lower: self.lower.extreme()?,
            presumed: self.presumed.extreme()?,
            upper: self.upper.extreme()?,
        })
    }
}
