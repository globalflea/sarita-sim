// Copyright (c) 2026 the Sarita project authors

//! The anchored schedule: virtual time ↔ wall time at the mode's speed or frame rate, the stall check that slips
//! the schedule (Swift's no-catch-up policy), and one non-blocking release (`tick`).

use super::driver::{Anchor, Pacer, status_of};
use super::target::{AdvanceOutcome, Paced};
use super::wall::WallClock;
use super::{PaceReport, PaceStatus, PacingMode};
use crate::time::VirtualTime;
use std::time::Duration;

/// Nanoseconds of a duration, saturating at `u64::MAX`.
fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// The virtual time the schedule releases at wall time `now`: `virt + ⌊(now − wall)·speed⌋` (saturating).
fn virt_at(anchor: &Anchor, now: Duration, speed: f64) -> VirtualTime {
    let wall = nanos(now.saturating_sub(anchor.wall)) as f64;
    let ahead = (wall * speed).floor();
    let ahead = if ahead >= u64::MAX as f64 {
        u64::MAX
    } else {
        ahead as u64
    };
    anchor.virt.saturating_add(VirtualTime::from_ticks(ahead))
}

/// The wall time at which the schedule releases `v`: `wall + ⌈(v − virt)/speed⌉` (saturating).
fn wall_of(anchor: &Anchor, v: VirtualTime, speed: f64) -> Duration {
    let ahead = v.ticks().saturating_sub(anchor.virt.ticks()) as f64;
    let wall = (ahead / speed).ceil();
    let wall = if wall >= u64::MAX as f64 {
        u64::MAX
    } else {
        wall as u64
    };
    anchor.wall.saturating_add(Duration::from_nanos(wall))
}

/// One frame at `hz` (at least 1 ns).
fn frame_len(hz: f64) -> Duration {
    let ns = (1e9 / hz).round();
    let ns = if ns >= u64::MAX as f64 {
        u64::MAX
    } else {
        ns as u64
    };
    Duration::from_nanos(ns.max(1))
}

/// Wall time of stepped frame `k` after the anchor.
fn frame_at(anchor: &Anchor, k: u64, hz: f64) -> Duration {
    let frame = nanos(frame_len(hz));
    anchor
        .wall
        .saturating_add(Duration::from_nanos(frame.saturating_mul(k)))
}

impl<C: WallClock> Pacer<C> {
    /// Anchors the schedule at wall `now` and the simulation's time, if it is not anchored yet.
    pub(super) fn ensure_anchor<P: Paced + ?Sized>(&mut self, sim: &P, now: Duration) {
        if self.anchor.is_none() {
            let virt = self.position.unwrap_or(VirtualTime::ZERO).max(sim.now());
            self.anchor = Some(Anchor {
                wall: now,
                virt,
                frames: 0,
            });
            self.position = Some(virt);
        }
    }

    /// Re-anchors an anchored schedule at the current wall time and position.
    pub(super) fn reanchor(&mut self) {
        if let (Some(anchor), Some(virt)) = (self.anchor.as_mut(), self.position) {
            *anchor = Anchor {
                wall: self.clock.now(),
                virt,
                frames: 0,
            };
        }
    }

    /// The position, or the simulation's time before the first call.
    pub(super) fn position_or<P: Paced + ?Sized>(&self, sim: &P) -> VirtualTime {
        self.position.unwrap_or_else(|| sim.now())
    }

    /// The wall deadline of `next` under the mode, `None` when it is due at once (as fast as possible, or not
    /// later than the position).
    pub(super) fn deadline(&self, next: VirtualTime, position: VirtualTime) -> Option<Duration> {
        let anchor = self.anchor.as_ref()?;
        if next <= position {
            return None;
        }
        match self.mode {
            PacingMode::AsFastAsPossible => None,
            PacingMode::Paced { speed } => Some(wall_of(anchor, next, speed)),
            PacingMode::Stepped { frame_rate_hz } => {
                Some(frame_at(anchor, anchor.frames + 1, frame_rate_hz))
            }
        }
    }

    /// Slips the schedule when the next thing due is more than the stall threshold late at `now`: re-anchors it
    /// at `now` and the position, so the lost time is not caught up. Returns whether it slipped.
    pub(super) fn slip_if_late<P: Paced + ?Sized>(&mut self, sim: &P, now: Duration) -> bool {
        let (Some(anchor), Some(position)) = (self.anchor, self.position) else {
            return false;
        };
        let Some(next) = sim.next_stop() else {
            return false;
        };
        let due = match self.mode {
            PacingMode::AsFastAsPossible => return false,
            PacingMode::Paced { speed } => wall_of(&anchor, next.max(position), speed),
            PacingMode::Stepped { frame_rate_hz } if next > position => {
                frame_at(&anchor, anchor.frames + 1, frame_rate_hz)
            }
            PacingMode::Stepped { .. } => return false,
        };
        if now.saturating_sub(due) <= self.stall_threshold {
            return false;
        }
        self.anchor = Some(Anchor {
            wall: now,
            virt: position,
            frames: 0,
        });
        self.slips += 1;
        true
    }

    /// One non-blocking release; `at_least` is a virtual time `run_for` slept until and must release.
    pub(super) fn tick_inner<P: Paced + ?Sized>(
        &mut self,
        sim: &mut P,
        at_least: Option<VirtualTime>,
    ) -> Result<PaceReport, P::Error> {
        let status = match self.state {
            super::driver::RunState::Running => None,
            super::driver::RunState::Paused => Some(PaceStatus::Paused),
            super::driver::RunState::Stopped => Some(PaceStatus::Stopped),
        };
        if let Some(status) = status {
            return Ok(self.report(sim, status, 0, false));
        }
        let now = self.clock.now();
        self.ensure_anchor(sim, now);
        let slipped = self.slip_if_late(sim, now);
        let position = self.position_or(sim);
        let budget = self.max_units_per_tick;
        let (units, outcome) = match (self.mode, self.anchor) {
            (PacingMode::Paced { speed }, Some(anchor)) => {
                let mut allowed = virt_at(&anchor, now, speed).max(position);
                if let Some(v) = at_least.filter(|_| !slipped) {
                    allowed = allowed.max(v);
                }
                let advance = sim.advance_to(allowed, budget)?;
                let caught_up = matches!(
                    advance.outcome,
                    AdvanceOutcome::Reached | AdvanceOutcome::Idle
                );
                let reached = if caught_up { allowed } else { sim.now() };
                self.position = Some(reached.max(position));
                (advance.units, advance.outcome)
            }
            (PacingMode::Stepped { frame_rate_hz }, Some(anchor)) => {
                self.stepped(sim, &anchor, now, frame_rate_hz, position)?
            }
            _ => {
                let advance = sim.advance_to(VirtualTime::MAX, budget)?;
                self.position = Some(sim.now().max(position));
                (advance.units, advance.outcome)
            }
        };
        Ok(self.report(sim, status_of(outcome), units, slipped))
    }

    /// A stepped release: what is due at the position costs no frame; then one later instant per elapsed frame.
    fn stepped<P: Paced + ?Sized>(
        &mut self,
        sim: &mut P,
        anchor: &Anchor,
        now: Duration,
        hz: f64,
        position: VirtualTime,
    ) -> Result<(u64, AdvanceOutcome), P::Error> {
        let frame = nanos(frame_len(hz));
        let elapsed = nanos(now.saturating_sub(anchor.wall)) / frame;
        let budget = self.max_units_per_tick;
        let first = sim.advance_to(position, budget)?;
        let (mut units, mut outcome) = (first.units, first.outcome);
        let mut frames = anchor.frames;
        let mut position = position;
        while outcome == AdvanceOutcome::Reached && frames < elapsed {
            let Some(next) = sim.next_stop() else {
                outcome = AdvanceOutcome::Idle;
                break;
            };
            let advance = sim.advance_to(next, budget.saturating_sub(units))?;
            units += advance.units;
            outcome = advance.outcome;
            if matches!(
                outcome,
                AdvanceOutcome::Reached | AdvanceOutcome::Idle | AdvanceOutcome::Finished
            ) {
                frames += 1;
                position = position.max(next);
            }
        }
        if outcome == AdvanceOutcome::Idle {
            frames = frames.max(elapsed);
        }
        if let Some(a) = self.anchor.as_mut() {
            a.frames = frames;
        }
        self.position = Some(position);
        Ok((units, outcome))
    }
}
