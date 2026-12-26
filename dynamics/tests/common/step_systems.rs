// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift's pre-step and post-step test systems that the run-loop tests need, built
//! on [`InOutTestSystem`].

use sarita_sim_dynamics::{DynError, Dynamics, LeafData, VarRef, forward_dynamics};

use super::systems::InOutTestSystem;

/// Swift `RigidBody.crossProduct`, operand order kept.
pub fn cross(a: &[f64], b: &[f64; 3]) -> [f64; 3] {
    let at = |i: usize| a.get(i).copied().unwrap_or(f64::NAN);
    [
        at(1) * b[2] - at(2) * b[1],
        at(2) * b[0] - at(0) * b[2],
        at(0) * b[1] - at(1) * b[0],
    ]
}

/// `PreStepTestSystemCpp` (C++ collection) and `PreStepTestSystem` (`prestep_test.py`): `preStep()` writes
/// `state_vector × [10, 5, −2]` to `state_vector_derived`. `python` selects the Python variant (`state_matrix` 7.89).
pub struct PreStepTestSystem {
    pub base: InOutTestSystem,
    derived: VarRef,
    python: bool,
}

impl PreStepTestSystem {
    fn build_with(d: &mut LeafData, python: bool) -> Result<Self, DynError> {
        let base = InOutTestSystem::build(d);
        if python {
            d.states.set_matrix(base.state_matrix, &[7.89; 9])?;
        }
        let derived = d.output_vector("state_vector_derived", 3, &[0.0; 3], "");
        Ok(Self { base, derived, python })
    }

    /// Swift `PreStepTestSystem()` (`prestep_test.py`).
    pub fn python(d: &mut LeafData) -> Result<Self, DynError> {
        Self::build_with(d, true)
    }

    /// Swift `PreStepTestSystemCpp()`.
    pub fn cpp(d: &mut LeafData) -> Result<Self, DynError> {
        Self::build_with(d, false)
    }
}

impl Dynamics for PreStepTestSystem {
    fn type_name(&self) -> &str {
        "PreStepTestSystem"
    }
    fn module_name(&self) -> &str {
        if self.python {
            "pysim.tests.prestep_test"
        } else {
            sarita_sim_dynamics::system::DEFAULT_MODULE
        }
    }
    /// Swift `updateDerivedStateVector()`.
    fn pre_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        let c = cross(d.states.get_vector(self.base.state_vector)?, &[10.0, 5.0, -2.0]);
        d.outputs.set_vector(self.derived, &c)
    }
    forward_dynamics!(base => do_step);
}

/// `PostStepTestSystem` (`poststep_test.py`): `postStep()` sets every state to twice its initial value.
pub struct PostStepTestSystem {
    pub base: InOutTestSystem,
}

impl PostStepTestSystem {
    pub fn build(d: &mut LeafData) -> Result<Self, DynError> {
        let base = InOutTestSystem::build(d);
        d.states.set_matrix(base.state_matrix, &[7.89; 9])?;
        Ok(Self { base })
    }
}

impl Dynamics for PostStepTestSystem {
    fn type_name(&self) -> &str {
        "PostStepTestSystem"
    }
    fn module_name(&self) -> &str {
        "pysim.tests.poststep_test"
    }
    fn post_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        d.states.set(self.base.state_scalar, 1.23 * 2.0)?;
        d.states.set_vector(self.base.state_vector, &[4.56 * 2.0; 3])?;
        d.states.set_matrix(self.base.state_matrix, &[7.89 * 2.0; 9])
    }
    forward_dynamics!(base => do_step);
}
