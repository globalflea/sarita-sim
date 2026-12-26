// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Building API for connections
//! and stores (`store`, `storeAll`, `storeRecursively`, `storeAllRecursively`, `setStoreInterval`).

use crate::error::DynError;
use crate::model::{Connection, Model, Node, SetKind, SystemId};
use crate::store::Store;
use crate::transfer::{End, Mode};
use crate::vars::{Shape, VarKind, VarRef};

/// Swift's spelling of a kind inside interpolated messages (`\(kind)` of `SimVariableKind`).
pub(crate) fn kind_word(k: VarKind) -> &'static str {
    match k {
        VarKind::Scalar => "scalar",
        VarKind::Vector => "vector",
        VarKind::Matrix => "matrix",
    }
}

impl Model {
    /// Connects `output` (output, state or der; composites: output port) of `source` to input `input` of `target`:
    /// scalar to scalar, vector to vector of the same length, matrix to matrix of the same shape. The current value
    /// is copied once, as Swift does; afterwards the connection runs, in insertion order, whenever `source`'s
    /// outputs are propagated, and rejects NaN.
    pub fn connect(&mut self, source: SystemId, output: &str, target: SystemId, input: &str) -> Result<(), DynError> {
        self.add_connection(source, output, target, input, None)
    }

    /// Connects element `element` of vector `output` of `source` to scalar input `input` of `target` (Swift
    /// `addConnection(…, outputElement:)`). `element` is signed like Swift's `Int`,
    /// so a negative index reports `IndexOutOfBounds`.
    pub fn connect_element(
        &mut self,
        source: SystemId,
        output: &str,
        target: SystemId,
        input: &str,
        element: i64,
    ) -> Result<(), DynError> {
        self.add_connection(source, output, target, input, Some(element))
    }

    fn add_connection(
        &mut self,
        source: SystemId,
        output: &str,
        target: SystemId,
        input: &str,
        element: Option<i64>,
    ) -> Result<(), DynError> {
        let unknown_source = || {
            DynError::UnknownVariable(format!(
                "Could not find output, state, or der '{output}' in source system"
            ))
        };
        let (source_set, var) = self.resolve(source, output, false).map_err(|_| unknown_source())?;
        let src_shape = self.set(source, source_set)?.shape(var).ok_or_else(unknown_source)?;
        let inputs = self.set(target, SetKind::Inputs)?;
        let found = inputs.slot(input).and_then(|r| inputs.shape(r).map(|s| (r, s)));
        let Some((target_input, dst_shape)) = found else {
            let msg = format!("Could not find match for output in input system ('{input}')");
            return Err(DynError::UnknownVariable(msg));
        };
        let (kind, element) = match element {
            Some(i) => {
                if src_shape.kind() != VarKind::Vector {
                    let msg = format!("Cannot index non-vector variable '{output}'");
                    return Err(DynError::TypeMismatch(msg));
                }
                if dst_shape.kind() != VarKind::Scalar {
                    let msg = format!("Indexed vector element from '{output}' can only connect to a scalar input");
                    return Err(DynError::TypeMismatch(msg));
                }
                let count = src_shape.len();
                let idx = usize::try_from(i).ok().filter(|&u| u < count);
                let Some(idx) = idx else {
                    return Err(DynError::IndexOutOfBounds {
                        name: output.to_string(),
                        index: i,
                        count,
                    });
                };
                (VarKind::Scalar, Some(idx))
            }
            None => {
                Self::check_direct(output, input, src_shape, dst_shape)?;
                (src_shape.kind(), None)
            }
        };
        self.copy_once(source, source_set, var, target, target_input, kind, element)?;
        let c = Connection {
            source_set,
            source: var,
            target,
            target_input,
            kind,
            element,
        };
        self.entry_mut(source)?.connections.push(c);
        Ok(())
    }

    /// Swift's checks for a direct connection.
    fn check_direct(output: &str, input: &str, src: Shape, dst: Shape) -> Result<(), DynError> {
        let (sk, dk) = (src.kind(), dst.kind());
        if sk != dk {
            let (s, d) = (kind_word(sk), kind_word(dk));
            let msg = format!("Could not find match for output '{output}' ({s}) in input '{input}' ({d})");
            return Err(DynError::TypeMismatch(msg));
        }
        match (src, dst) {
            (Shape::Vector(a), Shape::Vector(b)) if a != b => Err(DynError::DimensionMismatch(format!(
                "Vector connection dimension mismatch: {a} vs {b}"
            ))),
            (Shape::Matrix(..), Shape::Matrix(..)) if src != dst => Err(DynError::DimensionMismatch(format!(
                "Matrix connection dimension mismatch for '{output}' -> '{input}'"
            ))),
            _ => Ok(()),
        }
    }

    /// The initial copy at connect time: Swift's typed get/set without the NaN check of the running connection.
    #[allow(clippy::too_many_arguments)]
    fn copy_once(
        &mut self,
        source: SystemId,
        source_set: SetKind,
        var: VarRef,
        target: SystemId,
        target_input: VarRef,
        kind: VarKind,
        element: Option<usize>,
    ) -> Result<(), DynError> {
        let src = End {
            id: source,
            set: source_set,
            var,
        };
        let dst = End {
            id: target,
            set: SetKind::Inputs,
            var: target_input,
        };
        self.transfer(src, dst, kind, element, Mode::Link)
    }

    /// Connections owned by `id`, in insertion order (Swift `connections.connectionList`).
    pub fn connections(&self, id: SystemId) -> Result<&[Connection], DynError> {
        Ok(&self.entry(id)?.connections)
    }

    /// Records `name` of `id` at every observed sample (leaves: `outputs → states → ders → inputs`; composites:
    /// `outputs → inputs`) and lists it in the system's `stores` (Swift `store`).
    pub fn store(&mut self, id: SystemId, name: &str) -> Result<(), DynError> {
        let (set, var) = self
            .resolve(id, name, true)
            .map_err(|_| DynError::UnknownVariable(format!("Could not find variable '{name}' to store")))?;
        let shape = self.set(id, set)?.shape(var).unwrap_or(Shape::Scalar);
        self.entry_mut(id)?.store.add(name, set, var, shape);
        Ok(())
    }

    /// `storeAll`: every variable of `id` by name; leaves `inputs, states, ders, outputs`, composites `inputs,
    /// outputs`, each in `all_names` order.
    pub fn store_all(&mut self, id: SystemId) -> Result<(), DynError> {
        let kinds: &[SetKind] = match self.entry(id)?.node {
            Node::Leaf(_) => &[SetKind::Inputs, SetKind::States, SetKind::Ders, SetKind::Outputs],
            Node::Composite(_) => &[SetKind::Inputs, SetKind::Outputs],
        };
        for &k in kinds {
            let names: Vec<String> = self.set(id, k)?.all_names().map(str::to_string).collect();
            for n in &names {
                self.store(id, n)?;
            }
        }
        Ok(())
    }

    /// `storeRecursively`: stores `name` on `id` and on every descendant where it resolves.
    pub fn store_recursively(&mut self, id: SystemId, name: &str) -> Result<(), DynError> {
        if self.resolve(id, name, true).is_ok() {
            self.store(id, name)?;
        }
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            match self.entry(child)?.node {
                Node::Composite(_) => self.store_recursively(child, name)?,
                Node::Leaf(_) if self.resolve(child, name, true).is_ok() => self.store(child, name)?,
                Node::Leaf(_) => {}
            }
            i += 1;
        }
        Ok(())
    }

    /// `storeAllRecursively`: [`Model::store_all`] on `id` and every descendant, depth first.
    pub fn store_all_recursively(&mut self, id: SystemId) -> Result<(), DynError> {
        self.store_all(id)?;
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            match self.entry(child)?.node {
                Node::Composite(_) => self.store_all_recursively(child)?,
                Node::Leaf(_) => self.store_all(child)?,
            }
            i += 1;
        }
        Ok(())
    }

    /// `setStoreInterval`: minimum time between samples for `id` and, for a composite, every descendant.
    pub fn set_store_interval(&mut self, id: SystemId, interval: f64) -> Result<(), DynError> {
        self.entry_mut(id)?.store.set_interval(interval);
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            self.set_store_interval(child, interval)?;
            i += 1;
        }
        Ok(())
    }

    /// The recorded samples of `id` (Swift `res`, `storeHandler`).
    pub fn results(&self, id: SystemId) -> Result<&Store, DynError> {
        Ok(&self.entry(id)?.store)
    }

    /// The store of `id`, mutably (interval, capacity).
    pub fn results_mut(&mut self, id: SystemId) -> Result<&mut Store, DynError> {
        Ok(&mut self.entry_mut(id)?.store)
    }

    /// Child `i` of `id` (`None` past the end or for a leaf).
    pub(crate) fn child_at(&self, id: SystemId, i: usize) -> Option<SystemId> {
        self.composite(id).ok().and_then(|c| c.children.get(i).copied())
    }
}
