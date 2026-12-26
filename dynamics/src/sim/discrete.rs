// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Discrete-time updates, with a
//! progress guard: a system that does not move its schedule off the boundary is updated at most 100 times there and
//! then rescheduled to `boundary + max(dt, 1e-6)`.

use super::Simulation;
use crate::error::DynError;
use crate::math::swift_max;
use crate::model::SystemId;
use crate::system::Phase;

impl Simulation {
    /// Next update time of discrete leaf `id`.
    pub(crate) fn next_update(&self, id: SystemId) -> Result<f64, DynError> {
        Ok(self.model.leaf(id)?.next_update())
    }

    /// Updates discrete leaf `id` at `boundary` until its schedule leaves the boundary: `preStep`, `doStep` at the
    /// current time, derivatives copied into states, then the leaf's connections, per update.
    pub(crate) fn execute_discrete_step(&mut self, id: SystemId, boundary: f64, dt: f64) -> Result<(), DynError> {
        let mut safety_counter = 0u32;
        loop {
            self.model.run_leaf(id, Phase::PreStep)?;
            self.model.run_leaf(id, Phase::DoStep(self.time))?; // The current time, not `boundary`
            self.model.leaf_mut(id)?.copy_discrete_der_to_state();
            self.model.copy_outputs(id)?;
            safety_counter += 1;
            let next = self.next_update(id)?;
            if safety_counter >= 100 && next <= boundary + 1e-13 {
                let resume = boundary + swift_max(dt, 1e-6);
                self.model.leaf_mut(id)?.set_next_update(resume);
                return Ok(());
            }
            let on_boundary = (next - boundary).abs() <= 1e-12; // NaN ends it
            if !on_boundary {
                return Ok(());
            }
        }
    }
}
