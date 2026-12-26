// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Execution of the model by its owner: lifecycle phases, connection and port-link propagation, state packing.
//! Each function reproduces the call order of the Swift method named in its comment, so floating-point results and
//! last-writer-wins on fan-in come out as in Swift.

use crate::composite::PortLink;
use crate::error::DynError;
use crate::model::{Model, Node, SetKind, SystemId};
use crate::system::Phase;
use crate::transfer::{End, Mode};

#[derive(Clone, Copy)]
enum Links {
    In,
    Out,
}

impl Model {
    fn is_leaf(&self, id: SystemId) -> Result<bool, DynError> {
        Ok(matches!(self.entry(id)?.node, Node::Leaf(_)))
    }

    /// Whether `id` is a discrete-time leaf (composites are continuous, as in Swift's protocol default).
    pub(crate) fn is_discrete(&self, id: SystemId) -> Result<bool, DynError> {
        Ok(match &self.entry(id)?.node {
            Node::Leaf(l) => l.data().is_discrete(),
            Node::Composite(_) => false,
        })
    }

    pub(crate) fn run_leaf(&mut self, id: SystemId, phase: Phase) -> Result<(), DynError> {
        match &mut self.entry_mut(id)?.node {
            Node::Leaf(l) => l.run(phase),
            Node::Composite(_) => Ok(()),
        }
    }

    /// Runs the source's connections in insertion order, rejecting NaN (`SimConnectionHandler.copyOutputs`).
    fn run_connections(&mut self, id: SystemId) -> Result<(), DynError> {
        let mut i = 0;
        while let Some(c) = self.entry(id)?.connections.get(i).copied() {
            let src = End {
                id,
                set: c.source_set,
                var: c.source,
            };
            let dst = End {
                id: c.target,
                set: SetKind::Inputs,
                var: c.target_input,
            };
            self.transfer(src, dst, c.kind, c.element, Mode::Connection)?;
            i += 1;
        }
        Ok(())
    }

    /// Port transfers of composite `id` (`inPortTransfers` / `outPortTransfers`: no NaN check, as in Swift).
    fn run_links(&mut self, id: SystemId, which: Links) -> Result<(), DynError> {
        let mut i = 0;
        loop {
            let c = self.composite(id)?;
            let link: Option<PortLink> = match which {
                Links::In => c.in_links.get(i).copied(),
                Links::Out => c.out_links.get(i).copied(),
            };
            let Some(l) = link else { return Ok(()) };
            let port_set = match which {
                Links::In => SetKind::Inputs,
                Links::Out => SetKind::Outputs,
            };
            let port = End {
                id,
                set: port_set,
                var: l.port,
            };
            let child = End {
                id: l.child,
                set: l.child_set,
                var: l.child_var,
            };
            let (src, dst) = match which {
                Links::In => (port, child),
                Links::Out => (child, port),
            };
            self.transfer(src, dst, l.kind, l.element, Mode::Link)?;
            i += 1;
        }
    }

    /// `copyOutputs`: leaf connections; composite in-links, children, out-links, then its own connections. Public like
    /// Swift's, for tools and tests.
    pub fn copy_outputs(&mut self, id: SystemId) -> Result<(), DynError> {
        if !self.is_leaf(id)? {
            self.run_links(id, Links::In)?;
            let mut i = 0;
            while let Some(child) = self.child_at(id, i) {
                self.copy_outputs(child)?;
                i += 1;
            }
            self.run_links(id, Links::Out)?;
        }
        self.run_connections(id)
    }

    /// `preStep()` / `doStep(time:)`: a composite runs in-links, then for each continuous child the hook and that
    /// child's `copyOutputs`, then out-links. Swift swallows errors
    /// there (`try?`) and rethrows them from the `copyOutputs` that always follows; this propagates at once.
    pub(crate) fn step_phase(&mut self, id: SystemId, phase: Phase) -> Result<(), DynError> {
        if self.is_leaf(id)? {
            return self.run_leaf(id, phase);
        }
        self.run_links(id, Links::In)?;
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            if !self.is_discrete(child)? {
                self.step_phase(child, phase)?;
                self.copy_outputs(child)?;
            }
            i += 1;
        }
        self.run_links(id, Links::Out)
    }

    /// `postStep()`: every child (discrete ones too), then out-links.
    pub(crate) fn post_step(&mut self, id: SystemId) -> Result<(), DynError> {
        if self.is_leaf(id)? {
            return self.run_leaf(id, Phase::PostStep);
        }
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.post_step(child)?;
            i += 1;
        }
        self.run_links(id, Links::Out)
    }

    /// `finally()` on every leaf below `id`, depth first.
    pub(crate) fn finally(&mut self, id: SystemId) -> Result<(), DynError> {
        self.run_leaf(id, Phase::Finally)?;
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.finally(child)?;
            i += 1;
        }
        Ok(())
    }

    /// Leaves below `id` in traversal order (`collectLeafSystems`).
    pub(crate) fn collect_leaves(&self, id: SystemId, out: &mut Vec<SystemId>) -> Result<(), DynError> {
        if self.is_leaf(id)? {
            out.push(id);
        }
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.collect_leaves(child, out)?;
            i += 1;
        }
        Ok(())
    }

    /// Appends the continuous states (`ders = false`) or derivatives (`ders = true`) below `id`.
    pub(crate) fn pack(&self, id: SystemId, ders: bool, out: &mut Vec<f64>) -> Result<(), DynError> {
        if let Node::Leaf(l) = &self.entry(id)?.node {
            if ders {
                l.data().pack_ders(out)
            } else {
                l.data().pack_states(out)
            }
        }
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.pack(child, ders, out)?;
            i += 1;
        }
        Ok(())
    }

    /// Restores continuous states below `id` from `x` at `offset` (`unpackStates`).
    pub(crate) fn unpack(&mut self, id: SystemId, x: &[f64], offset: &mut usize) -> Result<(), DynError> {
        if let Node::Leaf(l) = &mut self.entry_mut(id)?.node {
            l.data_mut().unpack_states(x, offset);
        }
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.unpack(child, x, offset)?;
            i += 1;
        }
        Ok(())
    }

    /// Swift `valueRevision`: a leaf's four sets and parameters, or a composite's ports
    /// plus every child, as a wrapping sum. It changes whenever a stored value changes.
    pub fn value_revision(&self, id: SystemId) -> Result<u64, DynError> {
        let mut r = match &self.entry(id)?.node {
            Node::Leaf(l) => l.data().value_revision(),
            Node::Composite(c) => c.inputs.revision().wrapping_add(c.outputs.revision()),
        };
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            r = r.wrapping_add(self.value_revision(child)?);
            i += 1;
        }
        Ok(r)
    }

    /// `doStoreStep`: this system's store, then its children's.
    pub(crate) fn store_step(&mut self, id: SystemId, time: f64) -> Result<(), DynError> {
        let e = self.entry_mut(id)?;
        e.store.record_if_due(time, &e.node);
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.store_step(child, time)?;
            i += 1;
        }
        Ok(())
    }

    /// Every placed system with its path, depth first in registration order (`forEachSystem`).
    pub(crate) fn visit(&self) -> Result<Vec<(String, SystemId)>, DynError> {
        let mut out = Vec::new();
        let mut stack: Vec<SystemId> = self.roots.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            out.push((self.path(id)?, id));
            if let Ok(c) = self.composite(id) {
                stack.extend(c.children.iter().rev().copied());
            }
        }
        Ok(out)
    }
}
