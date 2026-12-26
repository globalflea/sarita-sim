// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Linking composite ports to children (`connectPortIn` / `connectPortOut`)
//! with Swift's checks, messages, initial-value rules and descriptor updates. The links are data
//! ([`PortLink`]) that the engine runs through `transfer.rs`.

use crate::composite::{PortLink, PortTarget};
use crate::error::DynError;
use crate::model::{Model, SetKind, SystemId};
use crate::ports::{Dir, all_zero, rows_of};
use crate::vars::{Shape, VarKind};
use crate::wiring::kind_word;

impl Model {
    /// Links input port `port` of `comp` to input `input` of its child `child` (`connectPortIn`).
    /// Initial values follow Swift: a scalar port still at 0.0 takes a non-zero child value, otherwise the port value
    /// goes to the child; a vector or matrix port of another shape, or all zero while the child is not, is
    /// re-registered with the child's shape and values, otherwise the port value goes to the child.
    pub fn connect_port_in(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        input: &str,
    ) -> Result<(), DynError> {
        let sub = self.sub_name(comp, child)?;
        let ports = &self.composite(comp)?.inputs;
        let found = ports.slot(port).and_then(|r| ports.shape(r).map(|s| (r, s)));
        let Some((p, port_shape)) = found else {
            let msg = format!("Could not find inport '{port}' in composite system");
            return Err(DynError::UnknownVariable(msg));
        };
        let inputs = self.set(child, SetKind::Inputs)?;
        let found = inputs.slot(input).and_then(|r| inputs.shape(r).map(|s| (r, s)));
        let Some((c, child_shape)) = found else {
            let msg = format!("Could not find input '{input}' in subsystem '{sub}'");
            return Err(DynError::UnknownVariable(msg));
        };
        let (pk, ck) = (port_shape.kind(), child_shape.kind());
        if pk != ck {
            let (a, b) = (kind_word(pk), kind_word(ck));
            let msg = format!("Inport '{port}' ({a}) cannot connect to '{input}' ({b})");
            return Err(DynError::TypeMismatch(msg));
        }
        let port_vals = self.set(comp, SetKind::Inputs)?.values(p).to_vec();
        let child_vals = self.set(child, SetKind::Inputs)?.values(c).to_vec();
        let take_child = match pk {
            VarKind::Scalar => port_vals.first() == Some(&0.0) && child_vals.first().is_some_and(|&v| v != 0.0),
            _ => port_shape != child_shape || (all_zero(&port_vals) && !all_zero(&child_vals)),
        };
        if take_child {
            let desc = self.port_description(comp, Dir::In, port)?;
            let ports = &mut self.composite_mut(comp)?.inputs;
            let new = match child_shape {
                Shape::Scalar => {
                    ports.set_scalar(p, child_vals.first().copied().unwrap_or(f64::NAN))?;
                    None
                }
                Shape::Vector(n) => {
                    ports.register_vector(port, n, &child_vals, &desc);
                    None
                }
                Shape::Matrix(r, k) => {
                    let rows = rows_of(&child_vals, r, k);
                    ports.register_matrix(port, r, k, &rows, &desc);
                    Some(rows)
                }
            };
            if let Some(d) = self.descriptor_mut(comp, Dir::In, port)? {
                match pk {
                    VarKind::Scalar => d.scalar_value = child_vals.first().copied(),
                    VarKind::Vector => d.vector_value = Some(child_vals.clone()),
                    VarKind::Matrix => d.matrix_value = new,
                }
            }
        } else {
            let child_set = self.set_mut(child, SetKind::Inputs)?;
            match port_shape {
                Shape::Scalar => child_set.set_scalar(c, port_vals.first().copied().unwrap_or(f64::NAN))?,
                Shape::Vector(_) => child_set.set_vector(c, &port_vals)?,
                Shape::Matrix(r, k) => child_set.set_matrix_shaped(c, (r, k), &port_vals)?,
            }
        }
        let link = PortLink {
            port: p,
            child,
            child_set: SetKind::Inputs,
            child_var: c,
            kind: pk,
            element: None,
        };
        self.composite_mut(comp)?.in_links.push(link);
        let target = PortTarget {
            subsystem: sub,
            target: input.to_string(),
        };
        if let Some(d) = self.descriptor_mut(comp, Dir::In, port)? {
            d.connections.push(target);
        }
        Ok(())
    }

    /// Links `output` (output, state or der; a composite child: output port) of child `child` to output port `port`
    /// of `comp` (`connectPortOut`). A vector or matrix port is re-registered with the source's shape and values.
    pub fn connect_port_out(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        output: &str,
    ) -> Result<(), DynError> {
        self.port_out(comp, port, child, output, None)
    }

    /// Links element `element` of vector `output` of child `child` to scalar output port `port`
    /// (`connectPortOut(…, outputElement:)`). An element that later falls out of range is skipped, as in Swift.
    pub fn connect_port_out_element(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        output: &str,
        element: i64,
    ) -> Result<(), DynError> {
        self.port_out(comp, port, child, output, Some(element))
    }

    fn port_out(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        output: &str,
        element: Option<i64>,
    ) -> Result<(), DynError> {
        let sub = self.sub_name(comp, child)?;
        let ports = &self.composite(comp)?.outputs;
        let found = ports.slot(port).and_then(|r| ports.shape(r).map(|s| (r, s)));
        let Some((p, port_shape)) = found else {
            let msg = format!("Could not find outport '{port}' in composite system");
            return Err(DynError::UnknownVariable(msg));
        };
        let no_source = || {
            DynError::UnknownVariable(format!(
                "Could not find matching output/state/der '{output}' in subsystem '{sub}'"
            ))
        };
        let (child_set, child_var) = self.resolve(child, output, false).map_err(|_| no_source())?;
        let source = self.set(child, child_set)?;
        let src_shape = source.shape(child_var).ok_or_else(no_source)?;
        let src_vals = source.values(child_var).to_vec();
        let (pk, sk) = (port_shape.kind(), src_shape.kind());
        let desc = self.port_description(comp, Dir::Out, port)?;
        let ports = &mut self.composite_mut(comp)?.outputs;
        let (kind, idx) = if let Some(i) = element {
            if sk != VarKind::Vector || pk != VarKind::Scalar {
                let msg = "Indexed outport connection requires vector source and scalar outport";
                return Err(DynError::TypeMismatch(msg.to_string()));
            }
            let idx = usize::try_from(i).ok().filter(|&u| u < src_vals.len());
            let Some(idx) = idx else {
                return Err(DynError::IndexOutOfBounds {
                    name: output.to_string(),
                    index: i,
                    count: src_vals.len(),
                });
            };
            let v = src_vals.get(idx).copied().unwrap_or(f64::NAN);
            ports.set_scalar(p, v)?;
            if let Some(d) = self.descriptor_mut(comp, Dir::Out, port)? {
                d.scalar_value = Some(v);
            }
            (VarKind::Scalar, Some(idx))
        } else {
            if pk != sk {
                return Err(no_source()); // An unknown variable, as in Swift
            }
            let mut matrix = None;
            match src_shape {
                Shape::Scalar => ports.set_scalar(p, src_vals.first().copied().unwrap_or(f64::NAN))?,
                Shape::Vector(n) => {
                    ports.register_vector(port, n, &src_vals, &desc);
                }
                Shape::Matrix(r, k) => {
                    let rows = rows_of(&src_vals, r, k);
                    ports.register_matrix(port, r, k, &rows, &desc);
                    matrix = Some(rows);
                }
            }
            if let Some(d) = self.descriptor_mut(comp, Dir::Out, port)? {
                match sk {
                    VarKind::Scalar => d.scalar_value = src_vals.first().copied(),
                    VarKind::Vector => d.vector_value = Some(src_vals.clone()),
                    VarKind::Matrix => d.matrix_value = matrix,
                }
            }
            (sk, None)
        };
        let link = PortLink {
            port: p,
            child,
            child_set,
            child_var,
            kind,
            element: idx,
        };
        self.composite_mut(comp)?.out_links.push(link);
        let target = PortTarget {
            subsystem: sub,
            target: output.to_string(),
        };
        if let Some(d) = self.descriptor_mut(comp, Dir::Out, port)? {
            d.connections.push(target);
        }
        Ok(())
    }
}
