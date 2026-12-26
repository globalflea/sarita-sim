// Copyright (c) 2026 the Sarita project authors

//! The bridge value and its entry points (Swift `HybridSimulation`'s stored properties, `init` and `run`).

use super::advance::micros_of;
use super::error::HybridError;
use super::handler::{HybridHandler, HybridRunObserver};
use super::keyframe::{HybridKeyframe, HybridKeyframeState};
use super::session::{Active, Session};
use super::trace::{HybridLoopTraceRecord, HybridScrubTraceCall, HybridScrubTraceRecord};
use super::{DEFAULT_SAME_INSTANT_LIMIT, HybridRunRequest, HybridRunStatus};
use crate::checkpoint::CheckpointStore;
use crate::choice::ChoiceOracle;
use crate::clock::SimulationClock;
use crate::event::SimEvent;
use crate::fel::FutureEventList;
use crate::time::VirtualTime;
use sarita_sim_dynamics::{HybridGrid, Simulation};

/// A continuous/discrete model run together with the DEVS kernel on one µs clock (Swift `HybridSimulation`).
/// See the [module documentation](super) for the ownership and slicing rules.
pub struct HybridSimulation {
    pub(crate) simulation: Simulation,
    pub(crate) clock: SimulationClock,
    pub(crate) fel: FutureEventList<SimEvent>,
    pub(crate) store: CheckpointStore<SimEvent, HybridKeyframeState>,
    /// The last keyframe sequence number given out (Swift `keyframeSequence`).
    pub(crate) keyframe_sequence: u64,
    /// The most handler steps (events dispatched plus discrete steps) a run may take at one µs; one more is
    /// `HybridError::ZenoLimit` (Swift `sameInstantLimit`, default 10 000).
    pub same_instant_limit: usize,
    /// Grid, solver state and progress between runs.
    pub(crate) session: Option<Session>,
    /// A run suspended between two slices.
    pub(crate) active: Option<Box<Active>>,
    pub(crate) loop_trace: Option<Vec<HybridLoopTraceRecord>>,
    pub(crate) scrub_trace: Option<Vec<HybridScrubTraceRecord>>,
    /// The caller named in scrub-trace records.
    pub(crate) trace_caller: String,
}

impl HybridSimulation {
    /// A bridge over `simulation`, `clock` and `fel`, with an empty keyframe store of the default capacity.
    #[must_use]
    pub fn new(
        simulation: Simulation,
        clock: SimulationClock,
        fel: FutureEventList<SimEvent>,
    ) -> Self {
        Self::with_store(simulation, clock, fel, CheckpointStore::default())
    }

    /// A bridge recording its keyframes into `store`.
    #[must_use]
    pub fn with_store(
        simulation: Simulation,
        clock: SimulationClock,
        fel: FutureEventList<SimEvent>,
        store: CheckpointStore<SimEvent, HybridKeyframeState>,
    ) -> Self {
        Self {
            simulation,
            clock,
            fel,
            store,
            keyframe_sequence: 0,
            same_instant_limit: DEFAULT_SAME_INSTANT_LIMIT,
            session: None,
            active: None,
            loop_trace: None,
            scrub_trace: None,
            trace_caller: "p1".to_string(),
        }
    }

    /// The model, the clock, the event list and the keyframe store, giving the bridge up (a suspended run and the
    /// session are dropped).
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        Simulation,
        SimulationClock,
        FutureEventList<SimEvent>,
        CheckpointStore<SimEvent, HybridKeyframeState>,
    ) {
        (self.simulation, self.clock, self.fel, self.store)
    }

    /// The model.
    #[must_use]
    pub fn simulation(&self) -> &Simulation {
        &self.simulation
    }

    /// The model, mutably (between calls).
    pub fn simulation_mut(&mut self) -> &mut Simulation {
        &mut self.simulation
    }

    /// The clock.
    #[must_use]
    pub fn clock(&self) -> &SimulationClock {
        &self.clock
    }

    /// The clock, mutably: pause, resume, or move it from outside (between slices a moved clock ends the run with
    /// `HybridError::ClockDesync` where the bridge next moves it, as Swift's external-clock guard).
    pub fn clock_mut(&mut self) -> &mut SimulationClock {
        &mut self.clock
    }

    /// The event list.
    #[must_use]
    pub fn fel(&self) -> &FutureEventList<SimEvent> {
        &self.fel
    }

    /// The event list, mutably (to schedule a run's initial events).
    pub fn fel_mut(&mut self) -> &mut FutureEventList<SimEvent> {
        &mut self.fel
    }

    /// The keyframe store.
    #[must_use]
    pub fn store(&self) -> &CheckpointStore<SimEvent, HybridKeyframeState> {
        &self.store
    }

    /// The keyframe store, mutably (to clear it, or discard keyframes after a time).
    pub fn store_mut(&mut self) -> &mut CheckpointStore<SimEvent, HybridKeyframeState> {
        &mut self.store
    }

    /// Whether a run is suspended or paused between two slices (Swift `isRunning` while a run awaits).
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    /// The session a run would continue: where it reached (µs), its sample grid's origin and interval (µs). `None`
    /// before the first run and after a failed one (the scenario layer's `step_until` rounds to this grid).
    pub(crate) fn session_grid(&self) -> Option<(i64, i64, i64)> {
        self.session.as_ref().map(|s| {
            (
                s.reached_micros,
                s.grid.origin_micros(),
                s.grid.interval_micros(),
            )
        })
    }

    /// Drops a suspended or paused run (cancelling it). Its session goes with it, as after a failed run: the next
    /// `run` starts a fresh session from the clock's time. Model, clock and event list stay where the run left
    /// them. Returns whether a run was dropped.
    pub fn cancel(&mut self) -> bool {
        self.active.take().is_some()
    }

    /// Starts recording boundary-loop trace records (trace validation; replaces records not taken).
    pub fn start_loop_trace(&mut self) {
        self.loop_trace = Some(Vec::new());
    }

    /// The records since [`HybridSimulation::start_loop_trace`] (recording goes on).
    pub fn take_loop_trace(&mut self) -> Vec<HybridLoopTraceRecord> {
        self.loop_trace
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub(crate) fn trace(&mut self, record: impl FnOnce() -> HybridLoopTraceRecord) {
        if let Some(records) = self.loop_trace.as_mut() {
            records.push(record());
        }
    }

    /// Runs from the clock's time to `request.until` (capped at the clock's `max_duration`), sampling every
    /// `sample_interval` and capturing a keyframe every `keyframe_interval` if given, both on a grid anchored where
    /// the session started (Swift `run`). A run that starts where the previous one ended, with the same interval,
    /// solver and keyframe interval, continues its session (a stopped run resumes). A call that returned
    /// `Suspended` or `Paused` is continued by calling again with the same request.
    pub fn run<E>(
        &mut self,
        request: &HybridRunRequest,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridRunStatus, HybridError<E>> {
        let continuing = self
            .active
            .as_ref()
            .map(|a| !a.run.replaying && a.request.same_run(request));
        if continuing != Some(true) {
            self.scrub_trace_call(
                HybridScrubTraceCall::Run,
                micros_of::<E>(request.until).unwrap_or(-1),
            );
        }
        let result = match continuing {
            Some(true) => self.drive(request.max_steps, oracle, handler, observer),
            Some(false) => Err(HybridError::AlreadyRunning),
            None => self.start_run(request, oracle, handler, observer),
        };
        self.scrub_trace_ret(HybridScrubTraceCall::Run, request.until, &result, None);
        result
    }

    fn start_run<E>(
        &mut self,
        request: &HybridRunRequest,
        oracle: &mut dyn ChoiceOracle,
        handler: &mut impl HybridHandler<E>,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridRunStatus, HybridError<E>> {
        let interval = interval_micros(request.sample_interval)?;
        let kf = request.keyframe_interval.map(interval_micros).transpose()?;
        micros_of::<E>(request.until)?;
        let start = micros_of(self.clock.now())?;
        let continues = self
            .session
            .as_ref()
            .is_some_and(|s| s.continues(start, interval, request, kf));
        if !continues {
            self.scrub_trace_new_session(start, kf.is_some());
            let grid = HybridGrid::new(start, interval)?;
            self.session = Some(Session::new(grid, request.solver, kf));
        }
        self.begin(*request, false)?;
        self.drive(request.max_steps, oracle, handler, observer)
    }

    /// Captures a keyframe now, between runs (Swift's public `captureKeyframe()`).
    /// `AlreadyRunning` while a run or scrub is suspended, `NoRun` before the first run.
    pub fn capture_keyframe<E>(
        &mut self,
        oracle: &mut dyn ChoiceOracle,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<HybridKeyframe, HybridError<E>> {
        self.scrub_trace_call(HybridScrubTraceCall::Capture, 0);
        let result = match (&self.active, self.session.clone()) {
            (Some(_), _) => Err(HybridError::AlreadyRunning),
            (None, None) => Err(HybridError::NoRun),
            (None, Some(session)) => self.capture_with(&session, oracle, observer),
        };
        self.scrub_trace_capture(&result);
        result
    }
}

/// An interval in µs: whole µs, at least 1 (Swift `invalidInterval`).
fn interval_micros<E>(interval: VirtualTime) -> Result<i64, HybridError<E>> {
    if !interval.is_whole_micros() {
        return Err(HybridError::NotWholeMicros(interval));
    }
    let micros = micros_of(interval)?;
    if micros <= 0 {
        return Err(HybridError::InvalidInterval(interval));
    }
    Ok(micros)
}
