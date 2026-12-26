// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Access to systems and their variable sets by id, and name resolution for connections and stores.

use crate::composite::Composite;
use crate::error::DynError;
use crate::leaf::LeafData;
use crate::model::{Model, Node, SetKind, SystemId};
use crate::system::{Dynamics, LeafSystem};
use crate::vars::{VarRef, VariableSet};

impl Model {
    /// Data of leaf `id`.
    pub fn leaf(&self, id: SystemId) -> Result<&LeafData, DynError> {
        match &self.entry(id)?.node {
            Node::Leaf(l) => Ok(l.data()),
            Node::Composite(_) => Err(DynError::UnknownSystem(format!("id {} is a composite", id.index()))),
        }
    }

    fn leaf_system(&self, id: SystemId) -> Result<&LeafSystem, DynError> {
        match &self.entry(id)?.node {
            Node::Leaf(l) => Ok(l),
            Node::Composite(_) => Err(DynError::UnknownSystem(format!("id {} is a composite", id.index()))),
        }
    }

    /// The behaviour of leaf `id` as its concrete type `T` (model-private fields; Swift `as?` on the object).
    pub fn behaviour<T: Dynamics>(&self, id: SystemId) -> Result<&T, DynError> {
        self.leaf_system(id)?
            .behaviour::<T>()
            .ok_or_else(|| DynError::TypeMismatch(format!("id {} is not a {}", id.index(), std::any::type_name::<T>())))
    }

    /// The behaviour of leaf `id` as `T`, mutably.
    pub fn behaviour_mut<T: Dynamics>(&mut self, id: SystemId) -> Result<&mut T, DynError> {
        match &mut self.entry_mut(id)?.node {
            Node::Leaf(l) => l.behaviour_mut::<T>().ok_or_else(|| {
                DynError::TypeMismatch(format!("id {} is not a {}", id.index(), std::any::type_name::<T>()))
            }),
            Node::Composite(_) => Err(DynError::UnknownSystem(format!("id {} is a composite", id.index()))),
        }
    }

    /// Module name (`pysim.compositesystem` for composites, Swift `SimCompositeSystem.systemModuleName`).
    pub fn module_name(&self, id: SystemId) -> Result<&str, DynError> {
        Ok(match &self.entry(id)?.node {
            Node::Leaf(l) => l.module_name(),
            Node::Composite(_) => crate::composite::COMPOSITE_MODULE,
        })
    }

    /// Data of leaf `id`, mutably.
    pub fn leaf_mut(&mut self, id: SystemId) -> Result<&mut LeafData, DynError> {
        match &mut self.entry_mut(id)?.node {
            Node::Leaf(l) => Ok(l.data_mut()),
            Node::Composite(_) => Err(DynError::UnknownSystem(format!("id {} is a composite", id.index()))),
        }
    }

    /// Composite `id`: ports, descriptors, children, forwarded parameters.
    pub fn composite(&self, id: SystemId) -> Result<&Composite, DynError> {
        match &self.entry(id)?.node {
            Node::Composite(c) => Ok(c),
            Node::Leaf(_) => Err(DynError::UnknownSystem(format!("id {} is a leaf", id.index()))),
        }
    }

    pub(crate) fn composite_mut(&mut self, id: SystemId) -> Result<&mut Composite, DynError> {
        match &mut self.entry_mut(id)?.node {
            Node::Composite(c) => Ok(c),
            Node::Leaf(_) => Err(DynError::UnknownSystem(format!("id {} is a leaf", id.index()))),
        }
    }

    /// Variable set `kind` of `id` (composites have inputs and outputs only).
    pub fn set(&self, id: SystemId, kind: SetKind) -> Result<&VariableSet, DynError> {
        node_set(&self.entry(id)?.node, kind)
            .ok_or_else(|| DynError::UnknownVariable(format!("{kind:?} of id {}", id.index())))
    }

    /// Variable set `kind` of `id`, mutably.
    pub fn set_mut(&mut self, id: SystemId, kind: SetKind) -> Result<&mut VariableSet, DynError> {
        let node = &mut self.entry_mut(id)?.node;
        let set = match (node, kind) {
            (Node::Leaf(l), SetKind::Inputs) => Some(&mut l.data_mut().inputs),
            (Node::Leaf(l), SetKind::Outputs) => Some(&mut l.data_mut().outputs),
            (Node::Leaf(l), SetKind::States) => Some(&mut l.data_mut().states),
            (Node::Leaf(l), SetKind::Ders) => Some(&mut l.data_mut().ders),
            (Node::Composite(c), SetKind::Inputs) => Some(&mut c.inputs),
            (Node::Composite(c), SetKind::Outputs) => Some(&mut c.outputs),
            (Node::Composite(_), _) => None,
        };
        set.ok_or_else(|| DynError::UnknownVariable(format!("{kind:?} of id {}", id.index())))
    }

    /// Resolves a connection source: leaves `outputs → states → ders`, composites `outputs` (Swift
    /// `resolveSourceVariableSet`). With `store`, `inputs` come last (`resolveStoreVariableSet`).
    pub(crate) fn resolve(&self, id: SystemId, name: &str, store: bool) -> Result<(SetKind, VarRef), DynError> {
        let order: &[SetKind] = match (&self.entry(id)?.node, store) {
            (Node::Leaf(_), false) => &[SetKind::Outputs, SetKind::States, SetKind::Ders],
            (Node::Leaf(_), true) => &[SetKind::Outputs, SetKind::States, SetKind::Ders, SetKind::Inputs],
            (Node::Composite(_), false) => &[SetKind::Outputs],
            (Node::Composite(_), true) => &[SetKind::Outputs, SetKind::Inputs],
        };
        for &kind in order {
            if let Ok(set) = self.set(id, kind)
                && let Some(r) = set.slot(name)
            {
                return Ok((kind, r));
            }
        }
        Err(DynError::UnknownVariable(format!("Could not find '{name}' in system")))
    }
}

pub(crate) fn node_set(node: &Node, kind: SetKind) -> Option<&VariableSet> {
    match (node, kind) {
        (Node::Leaf(l), SetKind::Inputs) => Some(&l.data().inputs),
        (Node::Leaf(l), SetKind::Outputs) => Some(&l.data().outputs),
        (Node::Leaf(l), SetKind::States) => Some(&l.data().states),
        (Node::Leaf(l), SetKind::Ders) => Some(&l.data().ders),
        (Node::Composite(c), SetKind::Inputs) => Some(&c.inputs),
        (Node::Composite(c), SetKind::Outputs) => Some(&c.outputs),
        (Node::Composite(_), _) => None,
    }
}
