// Copyright (c) 2026 the Sarita project authors

//! Stepping a [`ScenarioRun`]: [`ScenarioRun::step`] runs towards the document's end, [`ScenarioRun::step_until`]
//! towards a time before it. Both are bounded by a step budget and share one rule: a run
//! left suspended or paused is continued to the end it was started with, whatever the next call asks for, because
//! the bridge cannot change the end of a run in progress.
//!
//! `step_until` stops on the run's sample grid (the last sample time at or before the target), never between two
//! samples: ending a run between samples would split an integration step and change every later value, so the
//! results would depend on how a pacer slices time. On the grid, the next call continues the same session (sample
//! and keyframe grid, solver state), and stepping to the end in pieces gives the same series, bit for bit, as one
//! call.

use super::error::ScenarioError;
use super::observer::ScenarioObserver;
use super::run::{RunOutcome, ScenarioRun};
use crate::hybrid::HybridError;
use crate::time::VirtualTime;

impl ScenarioRun {
    /// Runs on for at most `max_steps` steps (handler steps plus integration attempts; `None`: no limit). Once the
    /// run has finished, does nothing and returns `Finished`; after a stop it resumes. A run that a
    /// [`Self::step_until`] left suspended is continued to that call's target first (`Finished` there).
    ///
    /// # Errors
    /// [`ScenarioError::Run`]: the run is then gone, and the next call starts a new session at the clock's time.
    pub fn step(&mut self, max_steps: Option<u64>) -> Result<RunOutcome, ScenarioError> {
        if self.last == Some(RunOutcome::Finished)
            && !self.hybrid.is_running()
            && self.time() >= self.until()
        {
            return Ok(RunOutcome::Finished);
        }
        self.advance(self.until(), max_steps)
    }

    /// Runs on until the last sample time at or before `target` (the document's end if `target` is at or past it),
    /// for at most `max_steps` steps. `Finished`: the clock is there; `Suspended`: call again (with this target or a
    /// later one: a suspended run is first continued to the time it started towards). When no sample time lies
    /// after the clock's time and at or before `target`, it does nothing and returns `Finished` (the pacer's frame
    /// has nothing to do). `Stopped` / `StoppedByMonitor` as for [`Self::step`]; the next call resumes.
    ///
    /// # Errors
    /// [`ScenarioError::Run`] (`not_whole_micros` for a target that is not a whole µs, and as for
    /// [`Self::step`]).
    pub fn step_until(
        &mut self,
        target: VirtualTime,
        max_steps: Option<u64>,
    ) -> Result<RunOutcome, ScenarioError> {
        if !target.is_whole_micros() {
            return Err(ScenarioError::Run(HybridError::NotWholeMicros(target)));
        }
        if self.hybrid.is_running() {
            return self.advance(self.until(), max_steps);
        }
        let target = self.on_grid(target.min(self.until()));
        if target <= self.time() {
            return Ok(RunOutcome::Finished);
        }
        self.advance(target, max_steps)
    }

    /// `target` (at most the end) moved back to the sample grid the next run will use: the session's when a run
    /// starting now continues it, else a fresh grid from the clock's time. The end itself is kept.
    fn on_grid(&self, target: VirtualTime) -> VirtualTime {
        if target >= self.until() {
            return target;
        }
        let now = self.time().as_micros();
        let interval = self.request.sample_interval.as_micros();
        let origin = match self.hybrid.session_grid() {
            Some((reached, origin, step))
                if u64::try_from(reached) == Ok(now) && u64::try_from(step) == Ok(interval) =>
            {
                u64::try_from(origin).unwrap_or(now)
            }
            _ => now,
        };
        let micros = target.as_micros();
        if micros <= origin || interval == 0 {
            return target.min(self.time());
        }
        let aligned = origin + (micros - origin) / interval * interval;
        VirtualTime::from_micros(aligned).unwrap_or(target)
    }

    /// One bounded call of the bridge towards `until`, or towards the end of the run left pending.
    fn advance(
        &mut self,
        until: VirtualTime,
        max_steps: Option<u64>,
    ) -> Result<RunOutcome, ScenarioError> {
        let until = match self.pending_until {
            Some(pending) if self.hybrid.is_running() => pending,
            _ => until,
        };
        let mut request = self.request;
        request.until = until;
        request.max_steps = max_steps;
        let mut observer = ScenarioObserver {
            log: &mut self.log,
            monitors: &mut self.monitors,
        };
        let result = self.hybrid.run(
            &request,
            &mut self.oracle,
            &mut self.handler,
            Some(&mut observer),
        );
        match result {
            Ok(status) => {
                let outcome = self.record(&status);
                self.pending_until =
                    matches!(outcome, RunOutcome::Suspended | RunOutcome::Paused).then_some(until);
                Ok(outcome)
            }
            Err(e) => {
                self.last = None;
                self.pending_until = None;
                Err(e.into())
            }
        }
    }
}
