// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Composite systems: ports, port descriptors, ordered children, port links stored as data, and
//! parameter forwarding resolved through the arena instead of weak references.

use std::collections::BTreeMap;

use crate::error::DynError;
use crate::model::{Model, Node, SetKind, SystemId};
use crate::params::ParameterSet;
use crate::vars::{VarKind, VarRef, VariableSet};

/// Module name of composites (Swift `SimCompositeSystem.systemModuleName`).
pub const COMPOSITE_MODULE: &str = "pysim.compositesystem";

/// Child endpoint of a port (Swift `SimPortTarget`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PortTarget {
    /// Name of the child subsystem.
    pub subsystem: String,
    /// Name of the child's input, output, state or derivative.
    pub target: String,
}

/// Metadata of a composite port (Swift `SimPortDescriptor`, `in_ports` / `out_ports`).
#[derive(Clone, Debug, PartialEq)]
pub struct PortDescriptor {
    /// Port kind.
    pub kind: VarKind,
    /// Initial scalar value (scalar ports).
    pub scalar_value: Option<f64>,
    /// Initial vector value (vector ports).
    pub vector_value: Option<Vec<f64>>,
    /// Initial matrix value, as rows (matrix ports).
    pub matrix_value: Option<Vec<Vec<f64>>>,
    /// Description.
    pub description: String,
    /// Child endpoints, in connection order.
    pub connections: Vec<PortTarget>,
}

/// Initial value of a new port, which also fixes its kind (Swift's `addPortIn*` / `addPortOut*` overloads).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PortValue<'a> {
    /// A scalar port.
    Scalar(f64),
    /// A vector port of `len()` elements.
    Vector(&'a [f64]),
    /// A matrix port of `len()` rows and as many columns as the first row (0 if there is none).
    Matrix(&'a [Vec<f64>]),
}

impl PortValue<'_> {
    pub(crate) fn descriptor(self, description: &str) -> PortDescriptor {
        let (kind, scalar_value, vector_value, matrix_value) = match self {
            Self::Scalar(v) => (VarKind::Scalar, Some(v), None, None),
            Self::Vector(v) => (VarKind::Vector, None, Some(v.to_vec()), None),
            Self::Matrix(m) => (VarKind::Matrix, None, None, Some(m.to_vec())),
        };
        PortDescriptor {
            kind,
            scalar_value,
            vector_value,
            matrix_value,
            description: description.to_string(),
            connections: Vec::new(),
        }
    }

    pub(crate) fn register(self, set: &mut VariableSet, name: &str, description: &str) -> VarRef {
        match self {
            Self::Scalar(v) => set.register_scalar(name, v, description),
            Self::Vector(v) => set.register_vector(name, v.len(), v, description),
            Self::Matrix(m) => {
                let cols = m.first().map_or(0, Vec::len);
                set.register_matrix(name, m.len(), cols, m, description)
            }
        }
    }
}

/// A composite port link: input port to a child input (`in`), or a child variable to an output port (`out`). The
/// kind is the port's kind when linked (Swift's closure picks `getScalar`/`getVector`/`getMatrix` by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PortLink {
    pub(crate) port: VarRef,
    pub(crate) child: SystemId,
    pub(crate) child_set: SetKind,
    pub(crate) child_var: VarRef,
    pub(crate) kind: VarKind,
    /// Out-links only: one element of a vector child variable into a scalar port.
    pub(crate) element: Option<usize>,
}

/// A composite system: ports, their descriptors, ordered children (ids into the same arena), port links and
/// forwarded parameters.
#[derive(Clone, Debug, Default)]
pub struct Composite {
    /// Input ports.
    pub inputs: VariableSet,
    /// Output ports.
    pub outputs: VariableSet,
    pub(crate) children: Vec<SystemId>,
    pub(crate) in_links: Vec<PortLink>,
    pub(crate) out_links: Vec<PortLink>,
    pub(crate) in_ports: BTreeMap<String, PortDescriptor>,
    pub(crate) out_ports: BTreeMap<String, PortDescriptor>,
    pub(crate) par_owners: BTreeMap<String, SystemId>,
}

impl Composite {
    /// Children in insertion order (Swift `orderedSubsystems`).
    pub fn children(&self) -> &[SystemId] {
        &self.children
    }

    /// Input port descriptors by name (Swift `inPorts`).
    pub fn in_ports(&self) -> &BTreeMap<String, PortDescriptor> {
        &self.in_ports
    }

    /// Output port descriptors by name (Swift `outPorts`).
    pub fn out_ports(&self) -> &BTreeMap<String, PortDescriptor> {
        &self.out_ports
    }

    /// Forwarded parameter names with the system each forwards to (Swift `parameterOwners`).
    pub fn forwarded_parameters(&self) -> &BTreeMap<String, SystemId> {
        &self.par_owners
    }
}

impl Model {
    /// Forwards parameter `variable` of composite `comp` to `system`'s parameters (Swift `pars.addPar`): a leaf's
    /// own set, or the forwarding of another composite. A later call for the same name replaces the owner.
    pub fn add_par(&mut self, comp: SystemId, system: SystemId, variable: &str) -> Result<(), DynError> {
        self.entry(system)?;
        self.composite_mut(comp)?
            .par_owners
            .insert(variable.to_string(), system);
        Ok(())
    }

    /// The leaf whose parameter set holds `variable` as seen from `id`: `id` itself for a leaf, otherwise the
    /// forwarding chain followed through nested composites (Swift `SimCompositeParameters.resolveOwner`, applied
    /// recursively by each typed accessor). A missing name is `UnknownParameter`; a forwarding cycle, on which
    /// Swift recurses without end, is `InvalidConfiguration`.
    pub fn parameter_owner(&self, id: SystemId, variable: &str) -> Result<SystemId, DynError> {
        let mut current = id;
        for _ in 0..=self.entries.len() {
            match &self.entry(current)?.node {
                Node::Leaf(_) => return Ok(current),
                Node::Composite(c) => {
                    current = *c
                        .par_owners
                        .get(variable)
                        .ok_or_else(|| DynError::UnknownParameter(variable.to_string()))?;
                }
            }
        }
        Err(DynError::InvalidConfiguration(format!(
            "parameter '{variable}' is forwarded in a cycle"
        )))
    }

    /// The parameter set that holds `variable` as seen from `id` (a leaf's own `pars`, or a composite's forwarding;
    /// Swift `cs.pars.getVector(…)` and the other getters).
    pub fn pars(&self, id: SystemId, variable: &str) -> Result<&ParameterSet, DynError> {
        let owner = self.parameter_owner(id, variable)?;
        Ok(&self.leaf(owner)?.pars)
    }

    /// The parameter set that holds `variable`, mutably (Swift `cs.pars.setVector(…)` and the other setters). A
    /// write bumps the owning leaf's parameter revision, which every composite above it sees through
    /// [`Model::value_revision`].
    pub fn pars_mut(&mut self, id: SystemId, variable: &str) -> Result<&mut ParameterSet, DynError> {
        let owner = self.parameter_owner(id, variable)?;
        Ok(&mut self.leaf_mut(owner)?.pars)
    }
}
