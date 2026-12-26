// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Building API for composite ports: port creation with descriptors and the convenience helpers
//! `addInputPort`, `addOutputPort`, `expandSingle*`. Linking ports to children is in `port_links.rs`.

use crate::composite::{PortDescriptor, PortValue};
use crate::error::DynError;
use crate::model::{Model, Placement, SystemId};
use crate::vars::VarRef;

/// Rows of a row-major `rows × cols` matrix (Swift's nested form; `rows` empty rows when `cols == 0`).
pub(crate) fn rows_of(flat: &[f64], rows: usize, cols: usize) -> Vec<Vec<f64>> {
    (0..rows)
        .map(|i| {
            flat.get(i * cols..(i + 1) * cols)
                .map_or_else(Vec::new, <[f64]>::to_vec)
        })
        .collect()
}

pub(crate) fn all_zero(v: &[f64]) -> bool {
    v.iter().all(|&x| x == 0.0)
}

#[derive(Clone, Copy)]
pub(crate) enum Dir {
    In,
    Out,
}

impl Model {
    /// Swift `subsystemName(for:)`: the name of `child` if it is a child of `comp`.
    pub(crate) fn sub_name(&self, comp: SystemId, child: SystemId) -> Result<String, DynError> {
        self.composite(comp)?;
        let e = self.entry(child)?;
        match e.placement {
            Placement::Child(p) if p == comp => Ok(e.name.clone()),
            _ => Err(DynError::UnknownSystem(
                "Argument is not a registered subsystem".to_string(),
            )),
        }
    }

    fn add_port(
        &mut self,
        comp: SystemId,
        dir: Dir,
        name: &str,
        value: PortValue,
        desc: &str,
    ) -> Result<VarRef, DynError> {
        let c = self.composite_mut(comp)?;
        let (set, ports) = match dir {
            Dir::In => (&mut c.inputs, &mut c.in_ports),
            Dir::Out => (&mut c.outputs, &mut c.out_ports),
        };
        let r = value.register(set, name, desc);
        ports.insert(name.to_string(), value.descriptor(desc));
        Ok(r)
    }

    /// Adds scalar input port `name` (`addPortInScalar`).
    pub fn add_port_in(&mut self, comp: SystemId, name: &str, initial: f64, desc: &str) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::In, name, PortValue::Scalar(initial), desc)
    }

    /// Adds vector input port `name` of `initial.len()` elements (`addPortInVector`).
    pub fn add_port_in_vector(
        &mut self,
        comp: SystemId,
        name: &str,
        initial: &[f64],
        desc: &str,
    ) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::In, name, PortValue::Vector(initial), desc)
    }

    /// Adds matrix input port `name` shaped like `initial` (`addPortInMatrix`; empty is `0 × 0`).
    pub fn add_port_in_matrix(
        &mut self,
        comp: SystemId,
        name: &str,
        initial: &[Vec<f64>],
        desc: &str,
    ) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::In, name, PortValue::Matrix(initial), desc)
    }

    /// Adds scalar output port `name` with its initial value (`addPortOutScalar`).
    pub fn add_port_out(&mut self, comp: SystemId, name: &str, initial: f64, desc: &str) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::Out, name, PortValue::Scalar(initial), desc)
    }

    /// Adds vector output port `name` (`addPortOutVector`).
    pub fn add_port_out_vector(
        &mut self,
        comp: SystemId,
        name: &str,
        initial: &[f64],
        desc: &str,
    ) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::Out, name, PortValue::Vector(initial), desc)
    }

    /// Adds matrix output port `name` (`addPortOutMatrix`).
    pub fn add_port_out_matrix(
        &mut self,
        comp: SystemId,
        name: &str,
        initial: &[Vec<f64>],
        desc: &str,
    ) -> Result<VarRef, DynError> {
        self.add_port(comp, Dir::Out, name, PortValue::Matrix(initial), desc)
    }

    pub(crate) fn descriptor_mut(
        &mut self,
        comp: SystemId,
        dir: Dir,
        port: &str,
    ) -> Result<Option<&mut PortDescriptor>, DynError> {
        let c = self.composite_mut(comp)?;
        Ok(match dir {
            Dir::In => c.in_ports.get_mut(port),
            Dir::Out => c.out_ports.get_mut(port),
        })
    }

    pub(crate) fn port_description(&self, comp: SystemId, dir: Dir, port: &str) -> Result<String, DynError> {
        let c = self.composite(comp)?;
        let d = match dir {
            Dir::In => c.in_ports.get(port),
            Dir::Out => c.out_ports.get(port),
        };
        Ok(d.map(|d| d.description.clone()).unwrap_or_default())
    }

    /// Creates scalar input port `name` at 0.0 and links it to `sub_input` of child `sub_name` (`addInputPort`).
    pub fn add_input_port(
        &mut self,
        comp: SystemId,
        name: &str,
        sub_name: &str,
        sub_input: &str,
        desc: &str,
    ) -> Result<(), DynError> {
        let sub = self.child_by_name(comp, sub_name)?;
        self.add_port_in(comp, name, 0.0, desc)?;
        self.connect_port_in(comp, name, sub, sub_input)
    }

    /// Creates scalar output port `name` at 0.0 and links it to `sub_output` of child `sub_name` (`addOutputPort`).
    pub fn add_output_port(
        &mut self,
        comp: SystemId,
        name: &str,
        sub_name: &str,
        sub_output: &str,
        desc: &str,
    ) -> Result<(), DynError> {
        let sub = self.child_by_name(comp, sub_name)?;
        self.add_port_out(comp, name, 0.0, desc)?;
        self.connect_port_out(comp, name, sub, sub_output)
    }

    /// Creates input port `port` with `initial` (which fixes its kind) and links it to `child_input` of `child`
    /// (`expandSingleInput`, all three overloads).
    pub fn expand_single_input(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        child_input: &str,
        initial: PortValue,
    ) -> Result<(), DynError> {
        self.add_port(comp, Dir::In, port, initial, "")?;
        self.connect_port_in(comp, port, child, child_input)
    }

    /// Creates output port `port` with `initial` and links `child_output` of `child` to it (`expandSingleOutput`).
    pub fn expand_single_output(
        &mut self,
        comp: SystemId,
        port: &str,
        child: SystemId,
        child_output: &str,
        initial: PortValue,
    ) -> Result<(), DynError> {
        self.add_port(comp, Dir::Out, port, initial, "")?;
        self.connect_port_out(comp, port, child, child_output)
    }
}
