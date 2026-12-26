// Copyright (c) 2026 the Sarita project authors

//! A run's position kept between calls (Swift `HybridSimulation.Session`), and the state of a run in progress
//! that a suspended slice keeps (the locals of Swift's `advanceLoop`).

use super::HybridRunRequest;
use super::keyframe::HybridRunState;
use super::summary::RunCounters;
use sarita_sim_dynamics::{Horizon, HybridGrid, HybridModel, HybridStepper, Solver};

/// Grid, solver state and progress, kept between runs so a run continues where the last one stopped.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Session {
    pub(crate) grid: HybridGrid,
    pub(crate) stepper: HybridStepper,
    pub(crate) last_sample_index: i64,
    pub(crate) keyframe_interval_micros: Option<i64>,
    pub(crate) last_keyframe_index: i64,
    pub(crate) reached_micros: i64,
    /// The end of the last run if it stopped before it (a trace `resume` may follow).
    pub(crate) stopped_end_micros: Option<i64>,
}

impl Session {
    /// A fresh session at `start`.
    pub(crate) fn new(
        grid: HybridGrid,
        solver: Solver,
        keyframe_interval_micros: Option<i64>,
    ) -> Self {
        let start = grid.origin_micros();
        Self {
            grid,
            stepper: HybridStepper::new(solver, grid.interval_micros() as f64 / 1e6),
            last_sample_index: -1,
            keyframe_interval_micros,
            last_keyframe_index: -1,
            reached_micros: start,
            stopped_end_micros: None,
        }
    }

    /// The session a keyframe's run state continues at `micros` (Swift `Session(resuming:at:)`).
    pub(crate) fn resuming(
        state: &HybridRunState,
        micros: i64,
    ) -> Result<Self, sarita_sim_dynamics::DynError> {
        if state.keyframe_interval_micros.is_some_and(|k| k <= 0) {
            return Err(sarita_sim_dynamics::DynError::InvalidConfiguration(
                format!(
                    "keyframe interval {:?} µs in a keyframe's run state",
                    state.keyframe_interval_micros
                ),
            ));
        }
        Ok(Self {
            grid: HybridGrid::new(state.grid_origin_micros, state.sample_interval_micros)?,
            stepper: HybridStepper::resuming(state.solver(), state.step_size),
            last_sample_index: state.last_sample_index,
            keyframe_interval_micros: state.keyframe_interval_micros,
            last_keyframe_index: state.last_keyframe_index,
            reached_micros: micros,
            stopped_end_micros: None,
        })
    }

    /// Keyframe index of `micros` on the keyframe grid (anchored at the sample grid's origin), if it is on it.
    pub(crate) fn keyframe_index(&self, micros: i64) -> Option<i64> {
        let interval = self.keyframe_interval_micros?;
        let offset = micros.checked_sub(self.grid.origin_micros())?;
        (offset >= 0 && offset % interval == 0).then_some(offset / interval)
    }

    /// The next keyframe's µs, if keyframes are on (saturating: a keyframe past `i64::MAX` is never due).
    pub(crate) fn next_keyframe_micros(&self) -> Option<i64> {
        let interval = self.keyframe_interval_micros?;
        Some(
            self.last_keyframe_index
                .saturating_add(1)
                .saturating_mul(interval)
                .saturating_add(self.grid.origin_micros()),
        )
    }

    /// Whether a run with `request` starting at `start` continues this session (Swift `startRun`'s test).
    pub(crate) fn continues(
        &self,
        start: i64,
        interval: i64,
        request: &HybridRunRequest,
        kf: Option<i64>,
    ) -> bool {
        self.reached_micros == start
            && self.grid.interval_micros() == interval
            && self.stepper.solver == request.solver
            && self.keyframe_interval_micros == kf
    }
}

/// Where a run in progress is in Swift's `advanceLoop`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Phase {
    /// Settling the instant `now`: dispatching due events (`events`), then due discrete updates; `progressed`
    /// says whether this round did anything (Swift `settle`'s locals).
    Settle { events: bool, progressed: bool },
    /// The instant is settled: stop check, sample, keyframe, plan.
    Boundary,
    /// The horizon to `next` is planned; it starts once the clock runs.
    Integrate { next: i64 },
    /// Integrating the horizon; `samples` are the inner samples observed so far.
    Horizon {
        horizon: Box<Horizon>,
        samples: Vec<i64>,
    },
    /// The horizon ended at `next`; the clock moves there once it runs.
    AdvanceClock { next: i64 },
}

impl Phase {
    /// The start of a boundary's settle.
    pub(crate) fn settle() -> Self {
        Self::Settle {
            events: true,
            progressed: false,
        }
    }
}

/// A run in progress: what a suspended or paused slice keeps.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Active {
    pub(crate) request: HybridRunRequest,
    /// The run's end after the clock's cap (µs).
    pub(crate) end: i64,
    pub(crate) model: HybridModel,
    pub(crate) run: RunCounters,
    pub(crate) now: i64,
    pub(crate) phase: Phase,
    pub(crate) session: Session,
}
