// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift's test systems translated: a subclass is a struct holding its base,
//! its `build` calls the base's first (Swift `super.init()`), inherited hooks are forwarded.

use sarita_sim_dynamics::system::PYTHON_MODULE;
use sarita_sim_dynamics::{DynError, Dynamics, LeafData, VarRef, forward_dynamics};

/// `InOutTestSystem.cpp`: copies inputs and states to outputs.
pub struct InOutTestSystem {
    pub input_scalar: VarRef,
    pub input_vector: VarRef,
    pub input_matrix: VarRef,
    pub state_scalar: VarRef,
    pub state_vector: VarRef,
    pub state_matrix: VarRef,
    io: [VarRef; 3],
    so: [VarRef; 3],
}

impl InOutTestSystem {
    pub fn build(d: &mut LeafData) -> Self {
        let zero3x3 = vec![vec![0.0; 3]; 3];
        let input_scalar = d.input("input_scalar", 0.0, "Input Scalar");
        let input_vector = d.input_vector("input_vector", 3, &[0.0; 3], "Input vector");
        let input_matrix = d.input_matrix("input_matrix", 3, 3, &zero3x3, "Input matrix");
        let desc = "Scalar state of the test system (constant at 1.23)";
        let (state_scalar, _) = d.state("state_scalar", "der_scalar", 1.23, desc);
        let desc = "Vector State of the test system (constant at 4.56)";
        let (state_vector, _) = d.state_vector("state_vector", "der_vector", 3, &[4.56; 3], desc);
        let desc = "Vector State of the test system (constant at 0.0)";
        let (state_matrix, _) = d.state_matrix("state_matrix", "der_matrix", (3, 3), &zero3x3, desc);
        let io = [
            d.output("input_output_scalar", 0.0, "Value of input scalar"),
            d.output_vector("input_output_vector", 3, &[0.0; 3], "Value of input vector"),
            d.output_matrix("input_output_matrix", 3, 3, &zero3x3, "Value of input matrix"),
        ];
        let so = [
            d.output("state_output_scalar", 0.0, "Value of staet scalar"),
            d.output_vector("state_output_vector", 3, &[0.0; 3], "Value of state vector"),
            d.output_matrix("state_output_matrix", 3, 3, &zero3x3, "Value of state matrix"),
        ];
        Self {
            input_scalar,
            input_vector,
            input_matrix,
            state_scalar,
            state_vector,
            state_matrix,
            io,
            so,
        }
    }

    /// Swift `doubleAllStates()`.
    pub fn double_all_states(&self, d: &mut LeafData) -> Result<(), DynError> {
        let s = d.states.get(self.state_scalar);
        d.states.set(self.state_scalar, s * 2.0)?;
        let v: Vec<f64> = d
            .states
            .get_vector(self.state_vector)?
            .iter()
            .map(|x| x * 2.0)
            .collect();
        d.states.set_vector(self.state_vector, &v)?;
        let m: Vec<f64> = d
            .states
            .get_matrix(self.state_matrix)?
            .iter()
            .map(|x| x * 2.0)
            .collect();
        d.states.set_matrix(self.state_matrix, &m)
    }
}

impl Dynamics for InOutTestSystem {
    fn type_name(&self) -> &str {
        "InOutTestSystem"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        d.outputs.set(self.io[0], d.inputs.get(self.input_scalar))?;
        d.outputs
            .set_vector(self.io[1], d.inputs.get_vector(self.input_vector)?)?;
        d.outputs
            .set_matrix(self.io[2], d.inputs.get_matrix(self.input_matrix)?)?;
        d.outputs.set(self.so[0], d.states.get(self.state_scalar))?;
        d.outputs
            .set_vector(self.so[1], d.states.get_vector(self.state_vector)?)?;
        d.outputs
            .set_matrix(self.so[2], d.states.get_matrix(self.state_matrix)?)
    }
}

/// `PythonInOutTestSystem: InOutTestSystem`: `state_matrix` starts at 7.89 everywhere.
pub struct PythonInOutTestSystem {
    pub base: InOutTestSystem,
}

impl PythonInOutTestSystem {
    pub fn build(d: &mut LeafData) -> Result<Self, DynError> {
        let base = InOutTestSystem::build(d);
        d.states.set_matrix(base.state_matrix, &[7.89; 9])?;
        Ok(Self { base })
    }
}

impl Dynamics for PythonInOutTestSystem {
    fn type_name(&self) -> &str {
        "InOutTestSystem"
    }
    fn module_name(&self) -> &str {
        PYTHON_MODULE
    }
    forward_dynamics!(base => do_step);
}

/// `PostStepTestSystemCpp: InOutTestSystem`: `postStep()` doubles every state.
pub struct PostStepTestSystemCpp {
    pub base: InOutTestSystem,
}

impl PostStepTestSystemCpp {
    pub fn build(d: &mut LeafData) -> Self {
        Self {
            base: InOutTestSystem::build(d),
        }
    }
}

impl Dynamics for PostStepTestSystemCpp {
    fn type_name(&self) -> &str {
        "PostStepTestSystem"
    }
    fn post_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        self.base.double_all_states(d)
    }
    forward_dynamics!(base => do_step);
}

/// `ParameterTestSystem.cpp`: outputs read from the four parameter kinds.
pub struct ParameterTestSystem {
    outs: [VarRef; 4],
}

impl ParameterTestSystem {
    pub fn build(d: &mut LeafData) -> Self {
        d.pars.register_vector("parameter_vector", &[], "Parameter vector");
        d.pars.register_matrix("parameter_matrix", &[], "Parameter Matrix");
        d.pars
            .register_map("parameter_map", Default::default(), "Parameter Map");
        d.pars
            .register_vector_map("parameter_vectormap", Default::default(), "Parameter Vector Map");
        let outs = [
            d.output("output_from_vector", 0.0, "Value of first element in parameter_vector"),
            d.output(
                "output_from_matrix",
                0.0,
                "Value of first column, first row in parameter_matrix",
            ),
            d.output("output_from_map", 0.0, "Value of element 'a' in parameter_map"),
            d.output(
                "output_from_vectormap",
                0.0,
                "Value of second element of 'a' in parameter_vectormap",
            ),
        ];
        Self { outs }
    }
}

impl Dynamics for ParameterTestSystem {
    fn type_name(&self) -> &str {
        "ParameterTestSystem"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        if let Some(&first) = d.pars.get_vector("parameter_vector")?.first() {
            d.outputs.set(self.outs[0], first)?;
        }
        if let Some(&first) = d.pars.get_matrix("parameter_matrix")?.first().and_then(|r| r.first()) {
            d.outputs.set(self.outs[1], first)?;
        }
        if let Some(&a) = d.pars.get_map("parameter_map")?.get("a") {
            d.outputs.set(self.outs[2], a)?;
        }
        if let Some(v) = d
            .pars
            .get_vector_map("parameter_vectormap")?
            .get("a")
            .filter(|v| v.len() > 1)
        {
            d.outputs.set(self.outs[3], v[1])?;
        }
        Ok(())
    }
}
