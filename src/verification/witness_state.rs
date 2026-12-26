// Copyright (c) 2026 the Sarita project authors

//! The state at a monitor's first violation (Swift's `Witness.state`), and saving the monitor.

use super::monitor::{MonitorState, TraceMonitor};

impl<S> TraceMonitor<S> {
    /// The state observed at the first violation's witness (`first_violation().1.index`): the observation that
    /// violated an invariant or step property, or the sample where a bounded formula's failure shows. `None`
    /// before any violation. Swift keeps it in `Witness.state`; Rust keeps `Witness` free of the state type.
    #[must_use]
    pub fn first_violation_state(&self) -> Option<&S> {
        self.state.first_violation_state.as_ref()
    }
}

impl<S: Clone> TraceMonitor<S> {
    /// A copy of what the monitor has learned, to [`restore`](Self::restore) later (e.g. at a keyframe).
    #[must_use]
    pub fn save(&self) -> MonitorState<S> {
        self.state.clone()
    }

    /// Keeps the state at the first violation's witness, once there is one. Called after each observation that
    /// started without a violation: the witness is then the current sample or one still in the buffer (a bounded
    /// formula's witness is at or after its oldest undecided index, which compaction keeps).
    pub(super) fn keep_violation_state(&mut self) {
        let Some((_, witness)) = &self.state.first_violation else {
            return;
        };
        let index = witness.index;
        let current = self
            .state
            .previous
            .as_ref()
            .filter(|_| index + 1 == self.state.observation_count);
        let sample = current.or_else(|| {
            index
                .checked_sub(self.state.buffer_start)
                .and_then(|k| self.state.buffer.get(k))
        });
        self.state.first_violation_state = sample.map(|sample| sample.state.clone());
    }
}
