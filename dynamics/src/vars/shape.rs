// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Kinds, shapes and keys of variables (Swift `SimVariableKind` and the name-or-handle lookups of `SimVariableSet`).

use crate::error::DynError;

use super::{VarRef, VariableSet};

/// Value category of a variable (Swift `SimVariableKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VarKind {
    /// One `f64`.
    Scalar,
    /// A fixed-length vector.
    Vector,
    /// A fixed-shape matrix, stored row-major.
    Matrix,
}

impl VarKind {
    /// Swift's spelling in type-mismatch messages (`"Variable 'x' is a vector"`, `"… is a Matrix"`).
    pub(crate) fn article_name(self) -> &'static str {
        match self {
            Self::Scalar => "a scalar",
            Self::Vector => "a vector",
            Self::Matrix => "a Matrix",
        }
    }
}

/// Shape of a variable; the values are a row-major slice of [`Shape::len`] elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// One value.
    Scalar,
    /// `n` values.
    Vector(usize),
    /// `rows × cols` values, row-major.
    Matrix(usize, usize),
}

impl Shape {
    /// The kind of this shape.
    pub fn kind(self) -> VarKind {
        match self {
            Self::Scalar => VarKind::Scalar,
            Self::Vector(_) => VarKind::Vector,
            Self::Matrix(..) => VarKind::Matrix,
        }
    }

    /// Number of values (`rows * cols` for a matrix).
    pub fn len(self) -> usize {
        match self {
            Self::Scalar => 1,
            Self::Vector(n) => n,
            Self::Matrix(r, c) => r.saturating_mul(c),
        }
    }

    /// Whether the shape holds no values (an empty vector, or a matrix with a zero dimension).
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// A way to name a variable of a [`VariableSet`]: its name (`&str`, `&String`; Swift's API) or its handle
/// ([`VarRef`]; what models keep). Lookups by name cost a map search, by handle an index.
pub trait VarKey: Copy {
    /// The handle this key names in `set`, or [`DynError::UnknownVariable`].
    fn locate(self, set: &VariableSet) -> Result<VarRef, DynError>;
}

impl VarKey for VarRef {
    fn locate(self, set: &VariableSet) -> Result<VarRef, DynError> {
        if self.index() < set.slot_count() {
            Ok(self)
        } else {
            Err(DynError::UnknownVariable(format!("handle {} of another set", self.0)))
        }
    }
}

impl VarKey for &str {
    fn locate(self, set: &VariableSet) -> Result<VarRef, DynError> {
        set.slot(self)
            .ok_or_else(|| DynError::UnknownVariable(self.to_string()))
    }
}

impl VarKey for &String {
    fn locate(self, set: &VariableSet) -> Result<VarRef, DynError> {
        self.as_str().locate(set)
    }
}
