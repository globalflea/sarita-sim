// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Owned variable storage: scalars, vectors and matrices in one
//! slot table, addressed by name (Swift's API) or by [`VarRef`] (what models keep):
//! - one slot per name, `Shape::{Scalar, Vector(n), Matrix(r, c)}` and row-major values;
//! - names list scalars, then vectors, then matrices, each in registration order; re-registering a name as another
//!   kind keeps the slot, changes the shape and moves the name to the end of the new kind;
//! - every registration bumps the revision; a write bumps it when an element differs
//!   under `!=`, so writing NaN always bumps (Swift skips the bump when the same array buffer comes back).

mod access;
mod format;
mod shape;

use std::collections::BTreeMap;

use crate::error::DynError;

pub use format::{format_g3, format_number};
pub use shape::{Shape, VarKey, VarKind};

/// Handle to one variable of one [`VariableSet`]. Slots are never removed, so a handle stays valid for the life of
/// the set, also when the name is re-registered as another kind (typed access then reports a type mismatch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VarRef(pub(crate) u32);

impl VarRef {
    /// Slot index.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Debug)]
struct Slot {
    name: String,
    shape: Shape,
    values: Vec<f64>,
    description: String,
}

/// Named variables of one system role (inputs, outputs, states or derivatives) with a revision counter
/// that changes whenever a stored value changes.
#[derive(Clone, Debug, Default)]
pub struct VariableSet {
    slots: Vec<Slot>,
    index: BTreeMap<String, VarRef>,
    /// Names by kind, in registration order: scalars, vectors, matrices.
    order: [Vec<VarRef>; 3],
    revision: u64,
}

fn kind_index(k: VarKind) -> usize {
    match k {
        VarKind::Scalar => 0,
        VarKind::Vector => 1,
        VarKind::Matrix => 2,
    }
}

fn differs(old: &[f64], new: &[f64]) -> bool {
    old.len() != new.len() || old.iter().zip(new).any(|(a, b)| a != b)
}

impl VariableSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&mut self, name: &str, shape: Shape, values: Vec<f64>, description: &str) -> VarRef {
        self.revision = self.revision.wrapping_add(1); // every registration
        let new_kind = kind_index(shape.kind());
        if let Some(&r) = self.index.get(name)
            && let Some(slot) = self.slots.get_mut(r.index())
        {
            let old_kind = kind_index(slot.shape.kind());
            if old_kind != new_kind {
                self.order[old_kind].retain(|&x| x != r);
                self.order[new_kind].push(r);
            }
            *slot = Slot {
                name: slot.name.clone(),
                shape,
                values,
                description: description.to_string(),
            };
            return r;
        }
        let r = VarRef(self.slots.len() as u32);
        self.slots.push(Slot {
            name: name.to_string(),
            shape,
            values,
            description: description.to_string(),
        });
        self.index.insert(name.to_string(), r);
        self.order[new_kind].push(r);
        r
    }

    /// Registers (or re-registers) scalar `name` (Swift `registerScalar`).
    pub fn register_scalar(&mut self, name: &str, initial: f64, description: &str) -> VarRef {
        self.register(name, Shape::Scalar, vec![initial], description)
    }

    /// Registers vector `name` of `count` elements: `initial` is copied as far as it goes, the rest is 0
    /// (Swift `registerVector`; `nil` and `[]` both mean zeros).
    pub fn register_vector(&mut self, name: &str, count: usize, initial: &[f64], description: &str) -> VarRef {
        let mut v = vec![0.0; count];
        let n = count.min(initial.len());
        v[..n].copy_from_slice(&initial[..n]);
        self.register(name, Shape::Vector(count), v, description)
    }

    /// Registers a `rows × cols` matrix: each row of `initial` is copied as far as it fits, the rest is 0.
    pub fn register_matrix(
        &mut self,
        name: &str,
        rows: usize,
        cols: usize,
        initial: &[Vec<f64>],
        desc: &str,
    ) -> VarRef {
        let mut v = vec![0.0; rows.saturating_mul(cols)];
        for (i, src) in initial.iter().take(rows).enumerate() {
            let n = cols.min(src.len());
            v[i * cols..i * cols + n].copy_from_slice(&src[..n]);
        }
        self.register(name, Shape::Matrix(rows, cols), v, desc)
    }

    /// Handle of `name`, if registered.
    pub fn slot(&self, name: &str) -> Option<VarRef> {
        self.index.get(name).copied()
    }

    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Whether `name` is registered (Swift `contains`).
    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    /// Kind of `name` (Swift `kind(of:)`).
    pub fn kind(&self, name: &str) -> Option<VarKind> {
        self.slot(name).and_then(|r| self.shape(r)).map(Shape::kind)
    }

    /// Shape behind `r`.
    pub fn shape(&self, r: VarRef) -> Option<Shape> {
        self.slots.get(r.index()).map(|s| s.shape)
    }

    /// Length of vector `name` (Swift `vectorCount`).
    pub fn vector_count(&self, name: &str) -> Option<usize> {
        match self.kind_shape(name)? {
            Shape::Vector(n) => Some(n),
            _ => None,
        }
    }

    /// `(rows, cols)` of matrix `name` (Swift `matrixDimensions`).
    pub fn matrix_dimensions(&self, name: &str) -> Option<(usize, usize)> {
        match self.kind_shape(name)? {
            Shape::Matrix(r, c) => Some((r, c)),
            _ => None,
        }
    }

    fn kind_shape(&self, name: &str) -> Option<Shape> {
        self.slot(name).and_then(|r| self.shape(r))
    }

    fn names_of(&self, k: VarKind) -> impl Iterator<Item = &str> {
        self.order[kind_index(k)].iter().map(|r| self.name(*r))
    }

    /// Scalar names in registration order (Swift `scalarNames`).
    pub fn scalar_names(&self) -> impl Iterator<Item = &str> {
        self.names_of(VarKind::Scalar)
    }

    /// Vector names in registration order (Swift `vectorNames`).
    pub fn vector_names(&self) -> impl Iterator<Item = &str> {
        self.names_of(VarKind::Vector)
    }

    /// Matrix names in registration order (Swift `matrixNames`).
    pub fn matrix_names(&self) -> impl Iterator<Item = &str> {
        self.names_of(VarKind::Matrix)
    }

    /// All names: scalars, then vectors, then matrices (Swift `allNames`, `__dir__` parity).
    pub fn all_names(&self) -> impl Iterator<Item = &str> {
        self.scalar_names()
            .chain(self.vector_names())
            .chain(self.matrix_names())
    }

    /// Name of the variable behind `r` (empty for a foreign handle).
    pub fn name(&self, r: VarRef) -> &str {
        self.slots.get(r.index()).map_or("", |s| s.name.as_str())
    }

    /// Registered description of `key` (Swift `getDescription`).
    pub fn description(&self, key: impl VarKey) -> Result<&str, DynError> {
        let r = key.locate(self)?;
        Ok(self.slots.get(r.index()).map_or("", |s| s.description.as_str()))
    }

    /// Every name with its description, sorted by name (Swift `descriptionMap`).
    pub fn description_map(&self) -> BTreeMap<&str, &str> {
        self.slots
            .iter()
            .map(|s| (s.name.as_str(), s.description.as_str()))
            .collect()
    }

    /// Counter that grows whenever a registration or a write changes a value.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}
