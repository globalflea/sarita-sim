// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Typed reads and writes of a [`VariableSet`] by name or handle, with Swift's checks and messages, and the revision
//! rule for writes (bump when any element differs).

use crate::error::DynError;

use super::{Shape, Slot, VarKey, VarKind, VarRef, VariableSet, differs};

impl VariableSet {
    /// The values behind `key` if it has kind `kind`; Swift's errors otherwise.
    fn typed(&self, key: impl VarKey, kind: VarKind) -> Result<(VarRef, &Slot), DynError> {
        let r = key.locate(self)?;
        let slot = self
            .slots
            .get(r.index())
            .ok_or_else(|| DynError::UnknownVariable(format!("slot {}", r.0)))?;
        if slot.shape.kind() == kind {
            Ok((r, slot))
        } else {
            let msg = format!("Variable '{}' is {}", slot.name, slot.shape.kind().article_name());
            Err(DynError::TypeMismatch(msg))
        }
    }

    /// Writes `values` (already checked to have the slot's length), bumping the revision if any element differs.
    fn write(&mut self, r: VarRef, values: &[f64]) {
        if let Some(slot) = self.slots.get_mut(r.index()) {
            if differs(&slot.values, values) {
                self.revision = self.revision.wrapping_add(1);
            }
            slot.values.clear();
            slot.values.extend_from_slice(values);
        }
    }

    /// Reads a scalar (Swift `getScalar`).
    pub fn get_scalar(&self, key: impl VarKey) -> Result<f64, DynError> {
        let (_, s) = self.typed(key, VarKind::Scalar)?;
        Ok(s.values.first().copied().unwrap_or(f64::NAN))
    }

    /// Writes a scalar (Swift `setScalar`).
    pub fn set_scalar(&mut self, key: impl VarKey, v: f64) -> Result<(), DynError> {
        let (r, _) = self.typed(key, VarKind::Scalar)?;
        self.write(r, &[v]);
        Ok(())
    }

    /// Scalar behind `r`, NaN if `r` is not a scalar of this set (Swift's dynamic-member read of a missing name).
    pub fn get(&self, r: VarRef) -> f64 {
        self.get_scalar(r).unwrap_or(f64::NAN)
    }

    /// Writes scalar `r` (the models' hot path; same as [`VariableSet::set_scalar`]).
    pub fn set(&mut self, r: VarRef, v: f64) -> Result<(), DynError> {
        self.set_scalar(r, v)
    }

    /// Reads a vector (Swift `getVector`).
    pub fn get_vector(&self, key: impl VarKey) -> Result<&[f64], DynError> {
        Ok(&self.typed(key, VarKind::Vector)?.1.values)
    }

    /// Writes a vector of the registered length (Swift `setVector`).
    pub fn set_vector(&mut self, key: impl VarKey, v: &[f64]) -> Result<(), DynError> {
        let (r, s) = self.typed(key, VarKind::Vector)?;
        if s.values.len() != v.len() {
            return Err(DynError::DimensionMismatch(
                "Dimension mismatch in assignment".to_string(),
            ));
        }
        self.write(r, v);
        Ok(())
    }

    /// Reads a matrix as a row-major slice.
    pub fn get_matrix(&self, key: impl VarKey) -> Result<&[f64], DynError> {
        Ok(&self.typed(key, VarKind::Matrix)?.1.values)
    }

    /// Reads a matrix as rows (Swift `getMatrix`).
    pub fn matrix_rows(&self, key: impl VarKey) -> Result<Vec<Vec<f64>>, DynError> {
        let (_, s) = self.typed(key, VarKind::Matrix)?;
        let Shape::Matrix(_, c) = s.shape else {
            return Ok(Vec::new());
        };
        Ok(if c == 0 {
            Vec::new()
        } else {
            s.values.chunks(c).map(<[f64]>::to_vec).collect()
        })
    }

    /// Writes a matrix from a row-major slice of `rows * cols` values.
    pub fn set_matrix(&mut self, key: impl VarKey, v: &[f64]) -> Result<(), DynError> {
        let (r, s) = self.typed(key, VarKind::Matrix)?;
        if s.values.len() != v.len() {
            return Err(DynError::DimensionMismatch("Matrix size outside boundary".to_string()));
        }
        self.write(r, v);
        Ok(())
    }

    /// Writes a matrix from rows, with Swift's checks and messages (Swift `setMatrix`).
    pub fn set_matrix_rows<R: AsRef<[f64]>>(&mut self, key: impl VarKey, rows: &[R]) -> Result<(), DynError> {
        let (r, s) = self.typed(key, VarKind::Matrix)?;
        let Shape::Matrix(nr, nc) = s.shape else { return Ok(()) };
        if rows.len() != nr {
            return Err(DynError::DimensionMismatch("Row size outside boundary".to_string()));
        }
        if rows.iter().any(|row| row.as_ref().len() != nc) {
            return Err(DynError::DimensionMismatch("Column size outside boundary".to_string()));
        }
        let flat: Vec<f64> = rows.iter().flat_map(|row| row.as_ref().iter().copied()).collect();
        self.write(r, &flat);
        Ok(())
    }

    /// Writes a `rows × cols` row-major matrix with the checks and messages of Swift `setMatrix` on its nested form:
    /// the row count first, then (if there are rows) the column count. Used by connections and port links.
    pub fn set_matrix_shaped(
        &mut self,
        key: impl VarKey,
        (rows, cols): (usize, usize),
        v: &[f64],
    ) -> Result<(), DynError> {
        let (r, s) = self.typed(key, VarKind::Matrix)?;
        let Shape::Matrix(nr, nc) = s.shape else { return Ok(()) };
        if rows != nr {
            return Err(DynError::DimensionMismatch("Row size outside boundary".to_string()));
        }
        if rows > 0 && cols != nc {
            return Err(DynError::DimensionMismatch("Column size outside boundary".to_string()));
        }
        if v.len() != s.values.len() {
            return Err(DynError::DimensionMismatch("Matrix size outside boundary".to_string()));
        }
        self.write(r, v);
        Ok(())
    }

    /// Raw values behind `r` whatever the kind (empty for a foreign handle).
    pub fn values(&self, r: VarRef) -> &[f64] {
        self.slots.get(r.index()).map_or(&[], |s| s.values.as_slice())
    }
}
