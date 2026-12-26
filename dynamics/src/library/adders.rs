// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Adder systems: `Adder`, `PythonAdder`,
//! `Adder3D`, `PythonAdder3D`, `Adder6D`, `ScalarAdder`. Sums run in Swift's loop order.

use crate::error::DynError;
use crate::leaf::LeafData;
use crate::system::{Dynamics, PYTHON_MODULE, Variant};
use crate::vars::{VarRef, VariableSet};

/// Adds two scalar inputs, `input1 + input2 -> output1` (`Adder.cpp`).
pub struct Adder {
    input1: VarRef,
    input2: VarRef,
    output1: VarRef,
}

impl Adder {
    /// Swift `Adder.docs`.
    pub const DOCS: &'static str = "Adds two scalar inputs (input1 + input2 -> output1).";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let input1 = d.input("input1", 0.0, "First scalar to be added");
        let input2 = d.input("input2", 0.0, "Second scalar to be added");
        let output1 = d.output("output1", 0.0, "Result of the addition");
        Self {
            input1,
            input2,
            output1,
        }
    }
}

impl Dynamics for Adder {
    fn type_name(&self) -> &str {
        "Adder"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let sum = d.inputs.get(self.input1) + d.inputs.get(self.input2);
        d.outputs.set(self.output1, sum)
    }
}

/// Swift `PythonAdder: Adder`.
pub fn python_adder(d: &mut LeafData) -> Variant<Adder> {
    Variant::new(Adder::build(d), "PythonAdder", PYTHON_MODULE)
}

/// The first `N` elements of vector `r`; Swift traps on a shorter array, this is a `DimensionMismatch`.
pub(super) fn elements<const N: usize>(set: &VariableSet, r: VarRef) -> Result<[f64; N], DynError> {
    let v = set.get_vector(r)?;
    v.get(..N)
        .and_then(|s| <[f64; N]>::try_from(s).ok())
        .ok_or_else(|| DynError::DimensionMismatch(format!("'{}' has {} elements, needs {N}", set.name(r), v.len())))
}

/// Adds two 3-vectors, `input1 + input2 -> output1` (`Adder3D.cpp`).
pub struct Adder3D {
    input1: VarRef,
    input2: VarRef,
    output1: VarRef,
}

impl Adder3D {
    /// Swift `Adder3D.docs`.
    pub const DOCS: &'static str = "Adds two 3D vector inputs (input1 + input2 -> output1).";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let zero = [0.0; 3];
        let input1 = d.input_vector("input1", 3, &zero, "First vector to be added");
        let input2 = d.input_vector("input2", 3, &zero, "Second vector to be added");
        let output1 = d.output_vector("output1", 3, &zero, "Result of the addition");
        Self {
            input1,
            input2,
            output1,
        }
    }
}

impl Dynamics for Adder3D {
    fn type_name(&self) -> &str {
        "Adder3D"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let i1: [f64; 3] = elements(&d.inputs, self.input1)?;
        let i2: [f64; 3] = elements(&d.inputs, self.input2)?;
        let sum = [i1[0] + i2[0], i1[1] + i2[1], i1[2] + i2[2]];
        d.outputs.set_vector(self.output1, &sum)
    }
}

/// Swift `PythonAdder3D: Adder3D`.
pub fn python_adder3d(d: &mut LeafData) -> Variant<Adder3D> {
    Variant::new(Adder3D::build(d), "PythonAdder3D", PYTHON_MODULE)
}

/// Sums 25 six-element vector inputs `input_0 … input_24` into `out` (`Adder6D.cpp`).
pub struct Adder6D {
    inputs: Vec<VarRef>,
    out: VarRef,
}

impl Adder6D {
    /// Swift `Adder6D.docs`.
    pub const DOCS: &'static str = "Sums 25 six-dimensional vector inputs into out.";
    /// Number of vector inputs (Swift `maxInputs`).
    pub const MAX_INPUTS: usize = 25;

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let zero6 = [0.0; 6];
        let inputs = (0..Self::MAX_INPUTS)
            .map(|k| d.input_vector(&format!("input_{k}"), 6, &zero6, ""))
            .collect();
        let out = d.output_vector("out", 6, &zero6, "Result of the addition");
        Self { inputs, out }
    }
}

impl Dynamics for Adder6D {
    fn type_name(&self) -> &str {
        "Adder6D"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let mut sum = [0.0; 6];
        for &r in &self.inputs {
            let v: [f64; 6] = elements(&d.inputs, r)?;
            for (s, x) in sum.iter_mut().zip(v) {
                *s += x; // inputs in order, element by element
            }
        }
        d.outputs.set_vector(self.out, &sum)
    }
}

/// Sums 10 scalar inputs `input_0 … input_9` into `out` (`ScalarAdder.cpp`).
pub struct ScalarAdder {
    inputs: Vec<VarRef>,
    out: VarRef,
}

impl ScalarAdder {
    /// Swift `ScalarAdder.docs`.
    pub const DOCS: &'static str = "Sums 10 scalar inputs (input_0 .. input_9 -> out).";
    /// Number of scalar inputs (Swift `maxInputs`).
    pub const MAX_INPUTS: usize = 10;

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let inputs = (0..Self::MAX_INPUTS)
            .map(|k| d.input(&format!("input_{k}"), 0.0, ""))
            .collect();
        let out = d.output("out", 0.0, "The sum of all inputs");
        Self { inputs, out }
    }
}

impl Dynamics for ScalarAdder {
    fn type_name(&self) -> &str {
        "ScalarAdder"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let mut sum = 0.0;
        for &r in &self.inputs {
            sum += d.inputs.get_scalar(r).unwrap_or(0.0);
        }
        d.outputs.set(self.out, sum)
    }
}
