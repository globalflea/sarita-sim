// Copyright (c) 2026 the Sarita project authors

//! The per-boundary calls of a hybrid run: begin and finish, output
//! propagation after events, the discrete schedule, due discrete updates and sample observation. Each sets the
//! simulation time to the boundary's seconds first, as Swift.

use super::grid::nearest_micros;
use super::{HybridGrid, HybridModel, HybridWork};
use crate::error::DynError;
use crate::model::SystemId;
use crate::sim::Simulation;
use crate::sim::problem::ModelProblem;

impl Simulation {
    /// The integration view of the model for a hybrid call, and the horizon buffers beside it.
    pub(crate) fn hybrid_parts<'a>(&'a mut self, m: &'a HybridModel) -> (ModelProblem<'a>, &'a mut HybridWork) {
        let problem = ModelProblem {
            model: &mut self.model,
            continuous: &m.continuous,
            all: &m.all,
            time: &mut self.time,
            sync_post_step: self.sync_post_step,
            halted: false,
            scratch: &mut self.scratch,
        };
        (problem, &mut self.hybrid_work)
    }

    /// The continuous states of `m` packed in order (Swift `packStates(_:)`).
    pub(crate) fn pack_hybrid(&self, m: &HybridModel, x: &mut Vec<f64>) -> Result<(), DynError> {
        x.clear();
        for &id in &m.continuous {
            self.model.pack(id, false, x)?;
        }
        Ok(())
    }

    /// Captures the topology, sets the time to `start_micros` and runs `pre_sim` where still due (Swift
    /// `beginHybridRun`).
    pub fn begin_hybrid_run(&mut self, start_micros: i64, grid: HybridGrid) -> Result<HybridModel, DynError> {
        let all = self.model.roots.clone();
        let mut leaf_ids = Vec::new();
        for &id in &all {
            self.model.collect_leaves(id, &mut leaf_ids)?;
        }
        let mut discrete = Vec::new();
        for &id in &leaf_ids {
            if self.model.is_discrete(id)? {
                discrete.push(id);
            }
        }
        self.time = grid.seconds(start_micros);
        for &id in &all {
            self.run_pre_sim(id)?;
        }
        let mut leaves = Vec::new();
        for (path, id) in self.model.visit()? {
            if self.model.leaf(id).is_ok() {
                leaves.push((path, id));
            }
        }
        let mut continuous = Vec::new();
        for &id in &all {
            if !self.model.is_discrete(id)? {
                continuous.push(id);
            }
        }
        Ok(HybridModel {
            all,
            continuous,
            discrete,
            leaves,
        })
    }

    /// `finally` on every system once, at the end of a hybrid run (Swift `finishHybridRun`).
    pub fn finish_hybrid_run(&mut self, m: &HybridModel) -> Result<(), DynError> {
        for &id in &m.all {
            self.model.finally(id)?;
        }
        Ok(())
    }

    /// Re-evaluates the model at the current states after an event changed inputs, states or parameters
    /// (Mealy feedthrough, Swift `propagateOutputs`).
    pub fn propagate_outputs(&mut self, m: &HybridModel, micros: i64, grid: HybridGrid) -> Result<(), DynError> {
        let t = grid.seconds(micros);
        self.time = t;
        let mut x = std::mem::take(&mut self.hybrid_work.pack);
        self.pack_hybrid(m, &mut x)?;
        let (mut p, _) = self.hybrid_parts(m);
        let r = p.sync(&x, t);
        self.hybrid_work.pack = x;
        r
    }

    /// The earliest discrete update, rounded to the nearest µs; `None` without discrete systems (Swift
    /// `nextDiscreteUpdateMicros`). A NaN schedule is an error.
    pub fn next_discrete_update_micros(&self, m: &HybridModel) -> Result<Option<i64>, DynError> {
        let mut next: Option<i64> = None;
        for &d in &m.discrete {
            let us = nearest_micros(self.model.leaf(d)?.next_update())?;
            next = Some(next.map_or(us, |n| n.min(us)));
        }
        Ok(next)
    }

    /// Runs every discrete system due at or before `micros`, in order, then the composites' `copy_outputs` if any
    /// ran; returns whether any ran (Swift `runDueDiscreteSystems`).
    pub fn run_due_discrete_systems(
        &mut self,
        m: &HybridModel,
        micros: i64,
        grid: HybridGrid,
    ) -> Result<bool, DynError> {
        let t = grid.seconds(micros);
        self.time = t;
        let mut ran = false;
        for &d in &m.discrete {
            if nearest_micros(self.model.leaf(d)?.next_update())? <= micros {
                self.execute_discrete_step(d, t, grid.interval_seconds())?;
                ran = true;
            }
        }
        if ran {
            for &id in &m.all {
                if self.model.composite(id).is_ok() {
                    self.model.copy_outputs(id)?;
                }
            }
        }
        Ok(ran)
    }

    /// Observes the sample at `micros` (`post_step` and stores) with the current states (Swift `observeSample`).
    /// Without post-step sync the observed states are put back, discarding `post_step` edits to continuous states
    /// as `simulate` does.
    pub fn observe_sample(&mut self, m: &HybridModel, micros: i64, grid: HybridGrid) -> Result<(), DynError> {
        let mut x = std::mem::take(&mut self.hybrid_work.pack);
        let r = self.observe_sample_with(m, micros, grid, &mut x);
        self.hybrid_work.pack = x;
        r
    }

    fn observe_sample_with(
        &mut self,
        m: &HybridModel,
        micros: i64,
        grid: HybridGrid,
        x: &mut Vec<f64>,
    ) -> Result<(), DynError> {
        self.pack_hybrid(m, x)?;
        let (mut p, _) = self.hybrid_parts(m);
        p.observe_values(x, grid.seconds(micros))?;
        if !self.sync_post_step {
            let mut offset = 0;
            for &id in &m.continuous {
                self.model.unpack(id, x, &mut offset)?;
            }
        }
        Ok(())
    }

    /// The watcher levels of every leaf of `m`, in order (Swift `watcherLevels`).
    pub(crate) fn read_levels(
        model: &crate::model::Model,
        leaves: &[(String, SystemId)],
        out: &mut Vec<bool>,
    ) -> Result<(), DynError> {
        out.clear();
        for (_, id) in leaves {
            model.leaf(*id)?.append_watcher_levels(out);
        }
        Ok(())
    }
}
