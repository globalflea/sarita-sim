// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The model: an arena owning every system, addressed by [`SystemId`], with connections and composite port links
//! stored as data (Swift: object identity, closures over weak references). Building API here; execution in `engine.rs`.

use crate::composite::Composite;
use crate::error::DynError;
use crate::store::Store;
use crate::system::LeafSystem;
use crate::vars::{VarKind, VarRef};

/// Index of a system in its [`Model`]'s arena: assigned at insertion, never reused while the model lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SystemId(u32);

impl SystemId {
    /// Arena index.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Which variable set of a system a connection, link or store reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetKind {
    /// Inputs (composite: input ports).
    Inputs,
    /// Outputs (composite: output ports).
    Outputs,
    /// States (leaves only).
    States,
    /// Derivatives (leaves only).
    Ders,
}

/// A connection from a source variable to a target input, owned by the source system (Swift `connectionList` and
/// the transfer closure it stands for).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    /// Set of the source variable (outputs, states or ders; composites: outputs).
    pub source_set: SetKind,
    /// Source variable.
    pub source: VarRef,
    /// Receiving system.
    pub target: SystemId,
    /// Receiving input.
    pub target_input: VarRef,
    /// Kind transferred: the source's kind when connected (`Scalar` for an element connection).
    pub kind: VarKind,
    /// `Some(i)`: element `i` of a vector source into a scalar input (Swift `outputElement`).
    pub element: Option<usize>,
}

#[allow(clippy::large_enum_variant)] // one per arena entry, never moved after insertion
pub(crate) enum Node {
    Leaf(LeafSystem),
    Composite(Composite),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    Detached,
    Root,
    Child(SystemId),
}

pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) placement: Placement,
    pub(crate) node: Node,
    pub(crate) connections: Vec<Connection>,
    pub(crate) store: Store,
}

/// Owner of all systems. Top-level order is `roots`; each composite orders its children.
#[derive(Default)]
pub struct Model {
    pub(crate) entries: Vec<Entry>,
    pub(crate) roots: Vec<SystemId>,
    /// Reusable buffer for vector and matrix transfers (connections, port links): no allocation per transfer.
    pub(crate) scratch: Vec<f64>,
}

fn unknown(id: SystemId) -> DynError {
    DynError::UnknownSystem(format!("id {}", id.0))
}

impl Model {
    /// An empty model.
    pub fn new() -> Self {
        Self::default()
    }

    fn insert(&mut self, node: Node) -> SystemId {
        let id = SystemId(self.entries.len() as u32);
        let e = Entry {
            name: String::new(),
            placement: Placement::Detached,
            node,
            connections: Vec::new(),
            store: Store::default(),
        };
        self.entries.push(e);
        id
    }

    /// Inserts a leaf, detached: it has an id but takes part in no run until added as a root or subsystem.
    pub fn insert_leaf(&mut self, leaf: LeafSystem) -> SystemId {
        self.insert(Node::Leaf(leaf))
    }

    /// Inserts an empty composite, detached.
    pub fn insert_composite(&mut self) -> SystemId {
        self.insert(Node::Composite(Composite::default()))
    }

    pub(crate) fn entry(&self, id: SystemId) -> Result<&Entry, DynError> {
        self.entries.get(id.index()).ok_or_else(|| unknown(id))
    }

    pub(crate) fn entry_mut(&mut self, id: SystemId) -> Result<&mut Entry, DynError> {
        self.entries.get_mut(id.index()).ok_or_else(|| unknown(id))
    }

    fn detached_entry(&mut self, id: SystemId) -> Result<&mut Entry, DynError> {
        let e = self.entry_mut(id)?;
        match e.placement {
            Placement::Detached => Ok(e),
            _ => Err(DynError::InvalidConfiguration(format!(
                "system '{}' is already placed",
                e.name
            ))),
        }
    }

    /// Adds `id` to the top level (`SimSimulation.addSystem`). Without a name it gets the lower-cased type name,
    /// then `_2`, `_3`, … as in Swift; an explicit name already in use is an error (Swift replaced the system).
    pub fn add_root(&mut self, id: SystemId, name: Option<&str>) -> Result<String, DynError> {
        let taken = |m: &Self, n: &str| {
            m.roots
                .iter()
                .any(|&r| m.entries.get(r.index()).is_some_and(|e| e.name == n))
        };
        let resolved = match name {
            Some(n) if taken(self, n) => return Err(DynError::InvalidConfiguration(format!("name '{n}' in use"))),
            Some(n) => n.to_string(),
            None => {
                let base = self.type_name(id)?.to_lowercase();
                let mut candidate = base.clone();
                let mut suffix = 2;
                while taken(self, &candidate) {
                    candidate = format!("{base}_{suffix}");
                    suffix += 1;
                }
                candidate
            }
        };
        let e = self.detached_entry(id)?;
        e.placement = Placement::Root;
        e.name = resolved.clone();
        self.roots.push(id);
        Ok(resolved)
    }

    /// Adds `child` to composite `parent` under `name` (`addSubsystem`).
    pub fn add_subsystem(&mut self, parent: SystemId, child: SystemId, name: &str) -> Result<(), DynError> {
        if self.child_by_name(parent, name).is_ok() {
            return Err(DynError::InvalidConfiguration(format!(
                "subsystem name '{name}' in use"
            )));
        }
        self.composite(parent)?;
        let e = self.detached_entry(child)?;
        e.placement = Placement::Child(parent);
        e.name = name.to_string();
        self.composite_mut(parent)?.children.push(child);
        Ok(())
    }

    /// Top-level systems in registration order.
    pub fn roots(&self) -> &[SystemId] {
        &self.roots
    }

    /// Type name (`CompositeSystem` for composites).
    pub fn type_name(&self, id: SystemId) -> Result<&str, DynError> {
        Ok(match &self.entry(id)?.node {
            Node::Leaf(l) => l.type_name(),
            Node::Composite(_) => "CompositeSystem",
        })
    }

    /// `/`-separated path from the top level (`plant`, `arm/pid`); empty for a detached system.
    pub fn path(&self, id: SystemId) -> Result<String, DynError> {
        let e = self.entry(id)?;
        match e.placement {
            Placement::Detached => Ok(String::new()),
            Placement::Root => Ok(e.name.clone()),
            Placement::Child(p) => Ok(format!("{}/{}", self.path(p)?, e.name)),
        }
    }

    /// The top-level system named `name`.
    pub fn root_by_name(&self, name: &str) -> Option<SystemId> {
        self.roots
            .iter()
            .copied()
            .find(|&r| self.entries.get(r.index()).is_some_and(|e| e.name == name))
    }

    /// The system at `path`.
    pub fn find(&self, path: &str) -> Result<SystemId, DynError> {
        let mut parts = path.split('/');
        let first = parts.next().unwrap_or_default();
        let mut id = self
            .root_by_name(first)
            .ok_or_else(|| DynError::UnknownSystem(path.to_string()))?;
        for part in parts {
            id = self.child_by_name(id, part)?;
        }
        Ok(id)
    }

    /// Child of composite `parent` named `name`.
    pub fn child_by_name(&self, parent: SystemId, name: &str) -> Result<SystemId, DynError> {
        let c = self.composite(parent)?;
        let found = c
            .children
            .iter()
            .copied()
            .find(|&k| self.entries.get(k.index()).is_some_and(|e| e.name == name));
        found.ok_or_else(|| DynError::UnknownSystem(name.to_string()))
    }
}
