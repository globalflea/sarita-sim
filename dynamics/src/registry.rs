// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! System constructors by module and type name, for configuration files. A plain value: no global table;
//! [`Registry::built_in`] returns a fresh copy of
//! the built-ins, a caller registers its own systems on its copy and passes it to the loader. Constructors are `fn`
//! pointers, so a registry is `Copy`-cheap to clone, `Send` and `Sync`, and captures nothing.

use std::collections::BTreeMap;

use crate::error::DynError;
use crate::library::{
    Adder, Adder3D, Adder6D, DiscretePID, LogisticMap, MassSpringDamper, PredatorPrey, PyMassSpringDamper,
    ReadTextInput, RigidBody, ScalarAdder, SquareWave, VanDerPol, py_van_der_pol, python_adder, python_adder3d,
};
use crate::system::{DEFAULT_MODULE, LeafSystem, PYTHON_MODULE};

/// Builds a new leaf (Swift `SystemConstructor`); fallible so subclasses that write to their base's variables in
/// their constructor can be registered.
pub type Constructor = fn() -> Result<LeafSystem, DynError>;

/// What [`Registry::make_system`] built.
pub enum MadeSystem {
    /// A leaf system.
    Leaf(Box<LeafSystem>),
    /// An empty composite (`CompositeSystem`, whatever the module, as Swift).
    Composite,
}

/// Constructors keyed `"module.Type"` and `"Type"` (Swift `SimSystemRegistry`).
#[derive(Clone, Debug, Default)]
pub struct Registry {
    constructors: BTreeMap<String, Constructor>,
}

impl Registry {
    /// An empty registry: only `CompositeSystem` resolves (Swift `SimSystemRegistry()`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Every built-in library system, in Swift's registration order (Swift `SimSystemRegistry.builtIn`), so the
    /// type-only key resolves as in Swift (`MassSpringDamper` alone gives the Python `PyMassSpringDamper`).
    pub fn built_in() -> Self {
        let mut r = Self::new();
        let (cpp, py) = (DEFAULT_MODULE, PYTHON_MODULE);
        r.register(cpp, "VanDerPol", || Ok(LeafSystem::new(VanDerPol::build)));
        r.register(py, "VanDerPol", || Ok(LeafSystem::new(py_van_der_pol)));
        r.register(cpp, "MassSpringDamper", || Ok(LeafSystem::new(MassSpringDamper::build)));
        r.register(py, "MassSpringDamper", || {
            Ok(LeafSystem::new(PyMassSpringDamper::build))
        });
        r.register(cpp, "PredatorPrey", || Ok(LeafSystem::new(PredatorPrey::build)));
        r.register(cpp, "SquareWave", || Ok(LeafSystem::new(SquareWave::build)));
        r.register(cpp, "LogisticMap", || Ok(LeafSystem::new(LogisticMap::build)));
        r.register(cpp, "DiscretePID", || Ok(LeafSystem::new(DiscretePID::build)));
        r.register(cpp, "ReadTextInput", || Ok(LeafSystem::new(ReadTextInput::build)));
        r.register(cpp, "Adder", || Ok(LeafSystem::new(Adder::build)));
        r.register(py, "PythonAdder", || Ok(LeafSystem::new(python_adder)));
        r.register(cpp, "Adder3D", || Ok(LeafSystem::new(Adder3D::build)));
        r.register(py, "PythonAdder3D", || Ok(LeafSystem::new(python_adder3d)));
        r.register(cpp, "Adder6D", || Ok(LeafSystem::new(Adder6D::build)));
        r.register(cpp, "ScalarAdder", || Ok(LeafSystem::new(ScalarAdder::build)));
        r.register(cpp, "RigidBody", || Ok(LeafSystem::new(RigidBody::build)));
        r
    }

    /// Registers `constructor` for `(module, type_name)`; it also answers lookups by `type_name` alone, the last
    /// registration of a type name winning (Swift `register(module:type:constructor:)`).
    pub fn register(&mut self, module: &str, type_name: &str, constructor: Constructor) {
        self.constructors.insert(format!("{module}.{type_name}"), constructor);
        self.constructors.insert(type_name.to_string(), constructor);
    }

    /// Whether `(module, type_name)` resolves, by the rule of [`Registry::make_system`].
    pub fn contains(&self, module: &str, type_name: &str) -> bool {
        type_name == "CompositeSystem" || self.lookup(module, type_name).is_some()
    }

    fn lookup(&self, module: &str, type_name: &str) -> Option<Constructor> {
        let full = format!("{module}.{type_name}");
        self.constructors
            .get(&full)
            .or_else(|| self.constructors.get(type_name))
            .copied()
    }

    /// Builds the system for `(module, type_name)`: `CompositeSystem` always, otherwise `"module.Type"`, then
    /// `"Type"` (Swift `makeSystem`). Unknown is `InvalidConfiguration` with Swift's message.
    pub fn make_system(&self, module: &str, type_name: &str) -> Result<MadeSystem, DynError> {
        if type_name == "CompositeSystem" {
            return Ok(MadeSystem::Composite);
        }
        match self.lookup(module, type_name) {
            Some(make) => make().map(|l| MadeSystem::Leaf(Box::new(l))),
            None => Err(DynError::InvalidConfiguration(format!(
                "Unregistered system type '{type_name}' in module '{module}'"
            ))),
        }
    }
}
