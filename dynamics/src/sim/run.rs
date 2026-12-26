// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The run loop: continuous systems
//! integrated in segments split at discrete update times, discrete systems updated before and after each segment,
//! stores sampled by the observer, and every run continuing from where the previous one ended.

use super::Simulation;
use super::problem::ModelProblem;
use crate::error::DynError;
use crate::math::swift_min;
use crate::model::SystemId;
use crate::ode::{Solver, integrate};

impl Simulation {
    /// Runs or continues the simulation for `duration` seconds with step / sampling interval `dt` and `solver`.
    /// A non-finite `duration` or `dt`, or `dt <= 0`, is an error; `duration <= 0` only runs `pre_sim` (where
    /// due) and `finally`. Ends early, at the observation where it fired, when a watcher halts the run.
    pub fn simulate(&mut self, duration: f64, dt: f64, solver: Solver) -> Result<(), DynError> {
        if !(duration.is_finite() && dt.is_finite() && dt > 0.0) {
            let msg = "Simulation duration must be finite and dt must be > 0";
            return Err(DynError::InvalidConfiguration(msg.to_string()));
        }
        let all = self.model.roots.clone();
        let mut continuous = Vec::new();
        let mut leaves = Vec::new();
        for &id in &all {
            if !self.model.is_discrete(id)? {
                continuous.push(id);
            }
            self.model.collect_leaves(id, &mut leaves)?;
        }
        let mut discrete = Vec::new();
        for &id in &leaves {
            if self.model.is_discrete(id)? {
                discrete.push(id);
            }
        }
        for &id in &all {
            self.run_pre_sim(id)?;
        }
        if duration > 0.0 {
            self.run_segments(self.time + duration, dt, &solver, &all, &continuous, &discrete)?;
        }
        for &id in &all {
            self.model.finally(id)?;
        }
        Ok(())
    }

    /// Swift's `while currentTime < endTime - 1e-13 && !haltedByBreak` loop.
    fn run_segments(
        &mut self,
        end: f64,
        dt: f64,
        solver: &Solver,
        all: &[SystemId],
        continuous: &[SystemId],
        discrete: &[SystemId],
    ) -> Result<(), DynError> {
        let mut halted = false;
        while self.time < end - 1e-13 && !halted {
            // Discrete systems due now, before the segment end is chosen.
            for &d in discrete {
                if self.next_update(d)? <= self.time + 1e-12 {
                    self.execute_discrete_step(d, self.time, dt)?;
                }
            }
            let mut inter_end = end;
            for &d in discrete {
                let next = self.next_update(d)?;
                inter_end = if next > self.time + 1e-13 {
                    swift_min(next, inter_end)
                } else {
                    swift_min(self.time + dt, inter_end)
                };
            }
            let mut x = Vec::new();
            for &id in continuous {
                self.model.pack(id, false, &mut x)?;
            }
            let start = self.time;
            let mut problem = ModelProblem {
                model: &mut self.model,
                continuous,
                all,
                time: &mut self.time,
                sync_post_step: self.sync_post_step,
                halted: false,
                scratch: &mut self.scratch,
            };
            integrate(solver, &mut problem, &mut x, start, inter_end, dt, &mut self.work)?;
            halted = problem.halted;
            if halted {
                break;
            }
            // The integrators may stop up to 1e-12 s short of `inter_end`.
            self.time = inter_end;
            for &d in discrete {
                let next = self.next_update(d)?;
                if (next - inter_end).abs() <= 1e-12 || next < inter_end {
                    self.execute_discrete_step(d, inter_end, dt)?;
                }
            }
            for &id in all {
                if self.model.composite(id).is_ok() {
                    self.model.copy_outputs(id)?;
                }
            }
        }
        Ok(())
    }
}
