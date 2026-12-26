// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Library systems (oscillators and adders; `LogisticMap`, `DiscretePID`;
//! `RigidBody`, `ReadTextInput`). Each is a struct with `build(&mut LeafData) -> Self` registering
//! Swift's variables in Swift's order, and a [`crate::Dynamics`] impl with Swift's equations; metadata-only Swift
//! subclasses are functions returning a [`crate::Variant`].

mod adders;
mod control;
mod oscillators;
mod read_text;
mod rigid_body;

pub use adders::{Adder, Adder3D, Adder6D, ScalarAdder, python_adder, python_adder3d};
pub use control::{DiscretePID, LogisticMap};
pub use oscillators::{MassSpringDamper, PredatorPrey, PyMassSpringDamper, SquareWave, VanDerPol, py_van_der_pol};
pub use read_text::ReadTextInput;
pub use rigid_body::RigidBody;
