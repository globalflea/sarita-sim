// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The simulation: owner of the [`Model`] and the run state. The run
//! loop is in `run.rs`, discrete updates in `discrete.rs`, the [`crate::OdeProblem`] handed to the integrators in
//! `problem.rs` (it also compares the watchers after every observation, `watch.rs`); the hybrid horizon is in
//! `crate::hybrid`.

mod discrete;
pub(crate) mod problem;
mod run;

use crate::error::DynError;
use crate::math::swift_max;
use crate::model::{Model, SystemId};
use crate::ode::SolverWork;
use crate::system::Phase;

/// A model plus its run state.
#[derive(Default)]
pub struct Simulation {
    pub(crate) model: Model,
    pub(crate) time: f64,
    /// Indexed by [`SystemId`]: whether `pre_sim` ran (Swift `preSimCompletedSystems`, keyed by object identity).
    pub(crate) pre_sim_done: Vec<bool>,
    /// Swift `syncPostStepToIntegratorStates`: post-step state edits flow back into `x`.
    pub sync_post_step: bool,
    /// Integrator buffers, kept across runs (no allocation per `simulate` once sized).
    work: SolverWork,
    /// Packing buffer of the [`problem::ModelProblem`].
    pub(crate) scratch: Vec<f64>,
    /// Buffers of the hybrid horizon.
    pub(crate) hybrid_work: crate::hybrid::HybridWork,
}

impl Simulation {
    /// An empty simulation at time 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// The model.
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// The model, mutably (building, setting values between runs).
    pub fn model_mut(&mut self) -> &mut Model {
        &mut self.model
    }

    /// Current simulation time in seconds (Swift `getTime()`).
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Swift `reset()`: time back to 0 and every system's `pre_sim` due again; values and histories stay.
    pub fn reset(&mut self) {
        self.time = 0.0;
        self.pre_sim_done.clear();
    }

    pub(crate) fn pre_sim_ran(&self, id: SystemId) -> bool {
        self.pre_sim_done.get(id.index()).copied().unwrap_or(false)
    }

    pub(crate) fn mark_pre_sim(&mut self, id: SystemId) {
        if self.pre_sim_done.len() <= id.index() {
            self.pre_sim_done.resize(id.index() + 1, false);
        }
        if let Some(flag) = self.pre_sim_done.get_mut(id.index()) {
            *flag = true;
        }
    }

    /// `runPreSimIfNeeded`: children first, each system once per simulation. A
    /// discrete leaf whose schedule lies before a `current_time > 0` (added mid-simulation) is moved to
    /// `now + max(next, 1e-9)`. Swift then also runs the composite's own `preSim()`, which calls every child's
    /// `preSim()` a second time; the Rust engine does not.
    pub(crate) fn run_pre_sim(&mut self, id: SystemId) -> Result<(), DynError> {
        let mut i = 0;
        while let Some(child) = self.model.child_at(id, i) {
            self.run_pre_sim(child)?;
            i += 1;
        }
        if self.pre_sim_ran(id) {
            return Ok(());
        }
        self.model.run_leaf(id, Phase::PreSim)?;
        let now = self.time;
        if self.model.is_discrete(id)? {
            let leaf = self.model.leaf_mut(id)?;
            let next = leaf.next_update();
            if now > 0.0 && next < now {
                leaf.set_next_update(now + swift_max(next, 1e-9));
            }
        }
        self.mark_pre_sim(id);
        Ok(())
    }
}
