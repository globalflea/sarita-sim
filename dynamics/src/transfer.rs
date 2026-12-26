// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! One value transfer between two variables of the model: what each Swift connection and port closure does. Both ends
//! are found by handle,
//! which names the same slot as Swift's by-name lookup for the life of the set, and the kind and shape are checked
//! again at every transfer with Swift's errors, as its typed `get`/`set` calls do. Vectors and matrices travel
//! through the model's reusable scratch buffer.

use crate::error::DynError;
use crate::model::{Model, SetKind, SystemId};
use crate::vars::{Shape, VarKind, VarRef};

/// One end of a transfer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct End {
    pub(crate) id: SystemId,
    pub(crate) set: SetKind,
    pub(crate) var: VarRef,
}

/// Connections reject NaN and fail on an element out of range; port links do neither and skip such an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Connection,
    Link,
}

impl Model {
    /// Copies `src` (read as `kind`, or element `element` of a vector) into `dst`.
    pub(crate) fn transfer(
        &mut self,
        src: End,
        dst: End,
        kind: VarKind,
        element: Option<usize>,
        mode: Mode,
    ) -> Result<(), DynError> {
        let mut buf = std::mem::take(&mut self.scratch);
        let r = self.transfer_with(&mut buf, src, dst, kind, element, mode);
        self.scratch = buf;
        r
    }

    fn transfer_with(
        &mut self,
        buf: &mut Vec<f64>,
        src: End,
        dst: End,
        kind: VarKind,
        element: Option<usize>,
        mode: Mode,
    ) -> Result<(), DynError> {
        let set = self.set(src.id, src.set)?;
        let check_nan = mode == Mode::Connection;
        if let Some(i) = element {
            let vec = set.get_vector(src.var)?;
            let Some(&v) = vec.get(i) else {
                if mode == Mode::Link {
                    return Ok(()); // skipped silently
                }
                return Err(DynError::IndexOutOfBounds {
                    name: set.name(src.var).to_string(),
                    index: i as i64,
                    count: vec.len(),
                });
            };
            if check_nan && v.is_nan() {
                return Err(DynError::NanOutput(format!("{}[{i}]", set.name(src.var))));
            }
            return self.set_mut(dst.id, dst.set)?.set_scalar(dst.var, v);
        }
        let nan = |set: &crate::vars::VariableSet| DynError::NanOutput(set.name(src.var).to_string());
        match kind {
            VarKind::Scalar => {
                let v = set.get_scalar(src.var)?;
                if check_nan && v.is_nan() {
                    return Err(nan(set));
                }
                self.set_mut(dst.id, dst.set)?.set_scalar(dst.var, v)
            }
            VarKind::Vector => {
                buf.clear();
                buf.extend_from_slice(set.get_vector(src.var)?);
                if check_nan && buf.iter().any(|v| v.is_nan()) {
                    return Err(nan(set));
                }
                self.set_mut(dst.id, dst.set)?.set_vector(dst.var, buf)
            }
            VarKind::Matrix => {
                buf.clear();
                buf.extend_from_slice(set.get_matrix(src.var)?);
                let (rows, cols) = match set.shape(src.var) {
                    Some(Shape::Matrix(r, c)) => (r, c),
                    _ => (0, 0),
                };
                if check_nan && buf.iter().any(|v| v.is_nan()) {
                    return Err(nan(set));
                }
                self.set_mut(dst.id, dst.set)?
                    .set_matrix_shaped(dst.var, (rows, cols), buf)
            }
        }
    }
}
