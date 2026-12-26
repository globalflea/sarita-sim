// Copyright (c) 2026 the Sarita project authors

//! The model and bridge state a hybrid keyframe adds to the kernel state (Swift `HybridKeyframeState`,
//! `HybridRunState`): the `H` of [`SimulationKeyframe<SimEvent, H>`], and its capture at the boundary loop's
//! keyframe points.

use super::advance::micros_of;
use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::handler::HybridRunObserver;
use super::session::Session;
use super::trace::HybridScrubTraceRecord;
use crate::checkpoint::{KeyframeParts, ScrubError, SimulationKeyframe};
use crate::choice::ChoiceOracle;
use crate::choice_log::RngSnapshot;
use crate::event::SimEvent;
use sarita_sim_dynamics::{SimSnapshot, Solver, SolverKind};
use serde::{Deserialize, Serialize};

/// A keyframe of a hybrid run.
pub type HybridKeyframe = SimulationKeyframe<SimEvent, HybridKeyframeState>;

/// The model and the run position a hybrid keyframe holds, so a scrub can restore them and re-run the bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HybridKeyframeState {
    /// The continuous/discrete model (states, inputs, outputs, parameters, watchers, store positions), exact.
    pub simulation: SimSnapshot,
    /// Where the bridge was in its run.
    pub run: HybridRunState,
}

/// A hybrid run's position: its sample grid, solver, adapted step size and the last sample and keyframe it took.
/// Every `f64` is stored as its bit pattern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HybridRunState {
    /// The sample grid's origin (µs).
    pub grid_origin_micros: i64,
    /// The sample interval (µs).
    pub sample_interval_micros: i64,
    /// The solver's algorithm.
    pub solver_kind: SolverKind,
    /// The solver's absolute tolerance.
    #[serde(with = "crate::exact")]
    pub absolute_error: f64,
    /// The solver's relative tolerance.
    #[serde(with = "crate::exact")]
    pub relative_error: f64,
    /// The solver's dense-output flag.
    pub dense_output: bool,
    /// The adapted step size; it carries across horizons, so a replay needs it to take the same steps.
    #[serde(with = "crate::exact")]
    pub step_size: f64,
    /// The last grid sample observed (−1: none).
    pub last_sample_index: i64,
    /// The keyframe interval (µs), if keyframes are on.
    pub keyframe_interval_micros: Option<i64>,
    /// The last keyframe index taken (−1: none).
    pub last_keyframe_index: i64,
}

impl HybridRunState {
    /// The solver.
    #[must_use]
    pub fn solver(&self) -> Solver {
        Solver {
            kind: self.solver_kind,
            absolute_error: self.absolute_error,
            relative_error: self.relative_error,
            dense_output: self.dense_output,
        }
    }

    pub(crate) fn of(s: &Session) -> Self {
        let solver = s.stepper.solver;
        Self {
            grid_origin_micros: s.grid.origin_micros(),
            sample_interval_micros: s.grid.interval_micros(),
            solver_kind: solver.kind,
            absolute_error: solver.absolute_error,
            relative_error: solver.relative_error,
            dense_output: solver.dense_output,
            step_size: s.stepper.step_size(),
            last_sample_index: s.last_sample_index,
            keyframe_interval_micros: s.keyframe_interval_micros,
            last_keyframe_index: s.last_keyframe_index,
        }
    }
}

impl HybridSimulation {
    /// Captures a keyframe of the clock, event list, generator, choice index, model and run position now
    /// (Swift `captureKeyframe(session:)`), records it and tells the observer. Nothing is recorded on an error
    /// (the sequence number is not consumed; an issued id may be).
    pub(crate) fn capture_with<E>(
        &mut self,
        session: &Session,
        oracle: &mut dyn ChoiceOracle,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridKeyframe, HybridError<E>> {
        let sequence = self.keyframe_sequence.saturating_add(1);
        let mut parts = KeyframeParts::new(
            self.store.issue_id(),
            self.clock.now(),
            sequence,
            self.clock.snapshot(),
            self.fel.snapshot(),
        );
        parts.rng = Some(RngSnapshot::of(oracle.generator()));
        parts.choice_index = oracle
            .choice_index()
            .map(|index| u64::try_from(index).unwrap_or(u64::MAX));
        parts.hybrid = Some(HybridKeyframeState {
            simulation: self.simulation.snapshot()?,
            run: HybridRunState::of(session),
        });
        let keyframe = SimulationKeyframe::create(parts).map_err(ScrubError::from)?;
        self.store
            .record(keyframe.clone())
            .map_err(ScrubError::from)?;
        self.keyframe_sequence = sequence;
        if self.scrub_trace.is_some() {
            let t = micros_of::<E>(keyframe.virtual_time)?;
            let record = HybridScrubTraceRecord::Keyframe {
                caller: self.trace_caller.clone(),
                t,
                lkf: session.last_keyframe_index,
            };
            self.scrub_trace_push(record);
        }
        if let Some(observer) = observer {
            observer.keyframe_captured(keyframe.virtual_time);
        }
        Ok(keyframe)
    }
}
