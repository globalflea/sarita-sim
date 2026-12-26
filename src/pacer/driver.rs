// Copyright (c) 2026 the Sarita project authors

//! The pacer value and its public operations: mode, pause, resume, stop, and the three ways to drive it
//! (`tick`, `step`, `run_for`). The anchored schedule and the stall policy are in `schedule.rs`.

use super::target::{AdvanceOutcome, Paced};
use super::wall::WallClock;
use super::{InvalidPacingMode, PaceReport, PaceStatus, PacingMode};
use crate::time::VirtualTime;
use std::time::Duration;

/// Default [`Pacer::stall_threshold`]: lateness up to a quarter second is caught up, more slips the schedule.
pub const DEFAULT_STALL_THRESHOLD: Duration = Duration::from_millis(250);

/// Default [`Pacer::max_units_per_tick`].
pub const DEFAULT_MAX_UNITS_PER_TICK: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunState {
    Running,
    Paused,
    Stopped,
}

/// The schedule's anchor: virtual time `virt` maps to wall time `wall`; `frames` counts stepped frames used since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Anchor {
    pub(super) wall: Duration,
    pub(super) virt: VirtualTime,
    pub(super) frames: u64,
}

/// A real-time pacing governor over a [`WallClock`] (Swift `SimulationPacer`). See the
/// [module documentation](super) for the schedule and the stall policy.
#[derive(Debug, Clone)]
pub struct Pacer<C> {
    pub(super) clock: C,
    pub(super) mode: PacingMode,
    pub(super) state: RunState,
    pub(super) anchor: Option<Anchor>,
    /// The virtual time released and reached so far (the schedule's position).
    pub(super) position: Option<VirtualTime>,
    pub(super) slips: u64,
    /// Lateness beyond this slips the schedule (Swift's no-catch-up policy); lateness within it is caught up.
    pub stall_threshold: Duration,
    /// The most units of work (events, or hybrid run slices) one `tick` does, so a call stays short.
    pub max_units_per_tick: u64,
}

impl<C: WallClock> Pacer<C> {
    /// A running pacer on `clock` in `mode`. The schedule is anchored at the first call that drives it.
    pub fn new(clock: C, mode: PacingMode) -> Result<Self, InvalidPacingMode> {
        Ok(Self {
            clock,
            mode: mode.validate()?,
            state: RunState::Running,
            anchor: None,
            position: None,
            slips: 0,
            stall_threshold: DEFAULT_STALL_THRESHOLD,
            max_units_per_tick: DEFAULT_MAX_UNITS_PER_TICK,
        })
    }

    /// The active mode.
    pub fn mode(&self) -> PacingMode {
        self.mode
    }

    /// Changes the mode, also while running (Swift `setPacingMode`): the schedule is re-anchored now, so the new
    /// speed applies from here on without a jump.
    pub fn set_mode(&mut self, mode: PacingMode) -> Result<(), InvalidPacingMode> {
        self.mode = mode.validate()?;
        self.reanchor();
        Ok(())
    }

    /// Pauses: calls do nothing until [`Pacer::resume`] (Swift `pause`).
    pub fn pause(&mut self) {
        if self.state == RunState::Running {
            self.state = RunState::Paused;
        }
    }

    /// Resumes after a pause (Swift `resume`); the paused wall time is not caught up.
    pub fn resume(&mut self) {
        if self.state == RunState::Paused {
            self.state = RunState::Running;
            self.reanchor();
        }
    }

    /// Stops for good: every later call returns [`PaceStatus::Stopped`] and does nothing.
    pub fn stop(&mut self) {
        self.state = RunState::Stopped;
    }

    /// Whether the pacer is paused.
    pub fn is_paused(&self) -> bool {
        self.state == RunState::Paused
    }

    /// Whether the pacer is stopped.
    pub fn is_stopped(&self) -> bool {
        self.state == RunState::Stopped
    }

    /// Whether calls drive the simulation (neither paused nor stopped).
    pub fn is_running(&self) -> bool {
        self.state == RunState::Running
    }

    /// How often the schedule slipped after a stall.
    pub fn slips(&self) -> u64 {
        self.slips
    }

    /// The virtual time released and reached so far, `None` before the first call.
    pub fn position(&self) -> Option<VirtualTime> {
        self.position
    }

    /// The wall clock.
    pub fn clock(&self) -> &C {
        &self.clock
    }

    /// The wall clock, mutably (a manual clock is moved through this).
    pub fn clock_mut(&mut self) -> &mut C {
        &mut self.clock
    }

    /// Releases what the wall clock allows now and returns without sleeping (at most
    /// [`Pacer::max_units_per_tick`] units): call it periodically, e.g. once per UI frame.
    pub fn tick<P: Paced + ?Sized>(&mut self, sim: &mut P) -> Result<PaceReport, P::Error> {
        self.tick_inner(sim, None)
    }

    /// Waits until the next thing is due under the mode, then does one unit of it: one event of an event list, or
    /// the hybrid run up to its next event or sample (Swift `stepNext`). Paused or stopped: does nothing.
    pub fn step<P: Paced + ?Sized>(&mut self, sim: &mut P) -> Result<PaceReport, P::Error> {
        if let Some(report) = self.inactive(sim) {
            return Ok(report);
        }
        let now = self.clock.now();
        self.ensure_anchor(sim, now);
        let slipped = self.slip_if_late(sim, now);
        let Some(next) = sim.next_stop() else {
            return Ok(self.report(sim, PaceStatus::Idle, 0, slipped));
        };
        let position = self.position_or(sim);
        let deadline = self.deadline(next, position).unwrap_or(now);
        self.clock.sleep_until(deadline);
        let mut units = 0;
        let outcome = loop {
            let advance = sim.advance_to(next, 1)?;
            units += advance.units;
            if advance.outcome != AdvanceOutcome::BudgetSpent || sim.now() >= next {
                break advance.outcome;
            }
        };
        let reached = !matches!(outcome, AdvanceOutcome::Held);
        if reached && next > position {
            if let (PacingMode::Stepped { .. }, Some(anchor)) = (self.mode, self.anchor.as_mut()) {
                anchor.frames += 1;
            }
            self.position = Some(next);
        }
        let status = match outcome {
            AdvanceOutcome::BudgetSpent => PaceStatus::OnSchedule,
            other => status_of(other),
        };
        Ok(self.report(sim, status, units, slipped))
    }

    /// Paces the simulation for `budget` of wall time: sleeps until each next thing is due and releases it,
    /// returning early when the simulation is idle, finished or held, or the pacer is paused or stopped. Units
    /// add up over the call.
    pub fn run_for<P: Paced + ?Sized>(
        &mut self,
        sim: &mut P,
        budget: Duration,
    ) -> Result<PaceReport, P::Error> {
        let end = self.clock.now().saturating_add(budget);
        let (mut units, mut slipped) = (0, false);
        loop {
            if let Some(report) = self.inactive(sim) {
                return Ok(PaceReport { units, ..report });
            }
            let now = self.clock.now();
            self.ensure_anchor(sim, now);
            let position = self.position_or(sim);
            let wake = match sim.next_stop() {
                _ if self.mode == PacingMode::AsFastAsPossible => Some((now, None)),
                None => None,
                Some(next) => self
                    .deadline(next, position)
                    .map(|d| (d, Some(next)))
                    .or(Some((now, Some(next)))),
            };
            let (wake, at_least) = match wake {
                Some((wake, next)) if wake <= end => (wake.max(now), next),
                _ => (end.max(now), None),
            };
            self.clock.sleep_until(wake);
            let report = self.tick_inner(sim, at_least)?;
            units += report.units;
            slipped |= report.slipped;
            let done = matches!(
                report.status,
                PaceStatus::Idle | PaceStatus::Finished | PaceStatus::Held
            );
            if done || self.clock.now() >= end {
                return Ok(PaceReport {
                    units,
                    slipped,
                    ..report
                });
            }
        }
    }

    /// The report for a paused or stopped pacer, `None` while running.
    fn inactive<P: Paced + ?Sized>(&self, sim: &P) -> Option<PaceReport> {
        let status = match self.state {
            RunState::Running => return None,
            RunState::Paused => PaceStatus::Paused,
            RunState::Stopped => PaceStatus::Stopped,
        };
        Some(self.report(sim, status, 0, false))
    }

    pub(super) fn report<P: Paced + ?Sized>(
        &self,
        sim: &P,
        status: PaceStatus,
        units: u64,
        slipped: bool,
    ) -> PaceReport {
        PaceReport {
            status,
            units,
            reached: sim.now(),
            slipped,
        }
    }
}

/// The status of a call that ended with `outcome`.
pub(super) fn status_of(outcome: AdvanceOutcome) -> PaceStatus {
    match outcome {
        AdvanceOutcome::Reached => PaceStatus::OnSchedule,
        AdvanceOutcome::BudgetSpent => PaceStatus::Behind,
        AdvanceOutcome::Held => PaceStatus::Held,
        AdvanceOutcome::Idle => PaceStatus::Idle,
        AdvanceOutcome::Finished => PaceStatus::Finished,
    }
}
