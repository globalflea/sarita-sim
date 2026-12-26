// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The model borrowed for one integration: Swift's `derivativeFn` and `observerFn` closures of `simulate` and the
//! methods they call (`syncModel`, `evaluateDerivatives`, `observe`)
//! as one value implementing [`OdeProblem`].

use crate::error::DynError;
use crate::model::{Model, SystemId};
use crate::ode::{Observation, OdeProblem, Verdict};
use crate::system::Phase;

/// One integration's view of the simulation.
pub(crate) struct ModelProblem<'a> {
    pub(crate) model: &'a mut Model,
    /// Top-level systems that are not discrete leaves (Swift `continuousSystems`).
    pub(crate) continuous: &'a [SystemId],
    /// Every top-level system (Swift `allSystems`).
    pub(crate) all: &'a [SystemId],
    /// The simulation's `currentTime`, set by every observation.
    pub(crate) time: &'a mut f64,
    pub(crate) sync_post_step: bool,
    /// Swift `haltedByBreak`: set when a watcher fired in an observation.
    pub(crate) halted: bool,
    pub(crate) scratch: &'a mut Vec<f64>,
}

impl ModelProblem<'_> {
    /// `syncModel`: unpack, `preStep` (continuous), `copyOutputs` (all), then `doStep` + `copyOutputs` (continuous).
    pub(crate) fn sync(&mut self, x: &[f64], t: f64) -> Result<(), DynError> {
        let mut offset = 0;
        for &id in self.continuous {
            self.model.unpack(id, x, &mut offset)?;
        }
        for &id in self.continuous {
            self.model.step_phase(id, Phase::PreStep)?;
        }
        for &id in self.all {
            self.model.copy_outputs(id)?;
        }
        for &id in self.continuous {
            self.model.step_phase(id, Phase::DoStep(t))?;
            self.model.copy_outputs(id)?;
        }
        Ok(())
    }

    fn pack(&mut self, ders: bool, out_len: usize) -> Result<(), DynError> {
        self.scratch.clear();
        for &id in self.continuous {
            self.model.pack(id, ders, self.scratch)?;
        }
        if self.scratch.len() != out_len {
            let msg = format!("model packs {} values, integrator holds {out_len}", self.scratch.len());
            return Err(DynError::DimensionMismatch(msg));
        }
        Ok(())
    }

    fn revision(&self) -> Result<u64, DynError> {
        let mut r = 0u64;
        for &id in self.all {
            r = r.wrapping_add(self.model.value_revision(id)?);
        }
        Ok(r)
    }

    /// Swift `sys.doComparison()` for every top-level system, every one evaluated even after one fired, each
    /// consuming the watchers that fired.
    fn comparisons_fired(&mut self) -> Result<bool, DynError> {
        let mut fired = false;
        for &id in self.all {
            if self.model.do_comparison(id)? {
                fired = true;
            }
        }
        Ok(fired)
    }

    /// Swift `observe`: sync, `postStep` on every system, optional post-step sync
    /// back into `x`, time, stores. Returns whether `postStep` changed a value. No watchers: the
    /// run loop compares after this, the hybrid horizon reads levels.
    pub(crate) fn observe_values(&mut self, x: &mut [f64], t: f64) -> Result<bool, DynError> {
        self.sync(x, t)?;
        let before = self.revision()?;
        for &id in self.all {
            self.model.post_step(id)?;
        }
        let changed = self.revision()? != before;
        if self.sync_post_step {
            self.pack(false, x.len())?;
            x.copy_from_slice(self.scratch);
        }
        *self.time = t;
        for &id in self.all {
            self.model.store_step(id, t)?;
        }
        Ok(changed)
    }
}

impl OdeProblem for ModelProblem<'_> {
    type Error = DynError;

    /// The derivatives of the synchronised model at `(x, t)`.
    fn derivative(&mut self, x: &[f64], t: f64, dxdt: &mut [f64]) -> Result<(), DynError> {
        self.sync(x, t)?;
        self.pack(true, dxdt.len())?;
        dxdt.copy_from_slice(self.scratch);
        Ok(())
    }

    /// An observation (sync, `post_step`, stores) and whether the run goes on.
    fn observe(&mut self, x: &mut [f64], t: f64) -> Result<Observation, DynError> {
        let changed = self.observe_values(x, t)?;
        if self.comparisons_fired()? {
            self.halted = true;
            return Ok(Observation {
                verdict: Verdict::Halt,
                rewrote_x: self.sync_post_step,
            });
        }
        let verdict = if changed {
            Verdict::ProceedAfterModelChange
        } else {
            Verdict::Proceed
        };
        Ok(Observation {
            verdict,
            rewrote_x: self.sync_post_step,
        })
    }
}
