// Copyright (c) 2026 the Sarita project authors

//! A public sliding minimum or maximum.

use super::robustness::SlidingExtreme;

/// Sliding minimum or maximum over a window whose two ends move the same way: a monotonic deque, amortised O(1)
/// per push and evict.
///
/// Pushing a value drops every earlier candidate it dominates (for a maximum, those `<=` it; for a minimum, those
/// `>=` it), so ties keep the newest index. Evicting drops candidates from the oldest end while their index is above
/// the bound, so it suits a window walked backwards, as the offline evaluator does: push sample `i` (the new low
/// end), then evict indices past the window's high end. The window does not check that indices are pushed in
/// order; the caller keeps them monotonic.
#[derive(Debug, Clone)]
pub struct SlidingWindow {
    inner: SlidingExtreme,
}

impl SlidingWindow {
    /// A sliding maximum (`true`) or minimum (`false`).
    #[must_use]
    pub fn new(keeps_maximum: bool) -> Self {
        Self {
            inner: SlidingExtreme::new(keeps_maximum),
        }
    }

    /// A sliding minimum.
    #[must_use]
    pub fn minimum() -> Self {
        Self::new(false)
    }

    /// A sliding maximum.
    #[must_use]
    pub fn maximum() -> Self {
        Self::new(true)
    }

    /// Whether this keeps the maximum (else the minimum).
    #[must_use]
    pub fn keeps_maximum(&self) -> bool {
        self.inner.keeps_maximum()
    }

    /// Adds `value` at `index`, dropping the candidates it dominates.
    pub fn push(&mut self, index: usize, value: f64) {
        self.inner.push(index, value);
    }

    /// Drops candidates from the oldest end while their index is above `bound`.
    pub fn evict_above(&mut self, bound: usize) {
        self.inner.evict_above(bound);
    }

    /// The extreme over the candidates left, or `None` if none are.
    #[must_use]
    pub fn extreme(&self) -> Option<f64> {
        self.inner.extreme()
    }

    /// The number of candidates kept (at most the number of values pushed and not evicted).
    #[must_use]
    pub fn candidate_count(&self) -> usize {
        self.inner.len()
    }

    /// Whether no candidate is left.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.len() == 0
    }
}
