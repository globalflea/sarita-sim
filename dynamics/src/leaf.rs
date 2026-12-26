// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The data a leaf system owns (Swift `SimSystem`'s stored properties and its registration, packing and discrete
//! copy methods). Hooks get `&mut LeafData` and nothing else of the model.

use crate::params::ParameterSet;
use crate::vars::{VarKind, VarRef, VariableSet};

/// A state and its derivative, with the kind they were registered as (Swift `StateDerBinding`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StateBinding {
    state: VarRef,
    der: VarRef,
    kind: VarKind,
}

/// Everything a leaf system owns besides its behaviour: the four variable sets, the parameters, the
/// state/derivative bindings in packing order, the watchers and the discrete schedule.
#[derive(Clone, Debug, Default)]
pub struct LeafData {
    /// Inputs (written by connections and port links before the hooks run).
    pub inputs: VariableSet,
    /// Outputs (read by connections after `do_step`).
    pub outputs: VariableSet,
    /// Continuous states (unpacked from the integrator) or discrete states.
    pub states: VariableSet,
    /// Derivatives, or next discrete states.
    pub ders: VariableSet,
    /// Parameters (Swift `pars`).
    pub pars: ParameterSet,
    bindings: Vec<StateBinding>,
    /// Threshold watchers (Swift `comparisons`; `watch.rs`).
    pub(crate) watchers: crate::watch::Watchers,
    discrete: bool,
    next_update: f64,
}

/// Swift's unified registration rule (`addState`/`addInput`/`addOutput`): `1 × 1` is a scalar, `cols == 1` a
/// vector of `rows`, anything else a `rows × cols` matrix.
fn unified(rows: usize, cols: usize) -> VarKind {
    if rows == 1 && cols == 1 {
        VarKind::Scalar
    } else if cols == 1 {
        VarKind::Vector
    } else {
        VarKind::Matrix
    }
}

impl LeafData {
    /// Registers a scalar input (Swift `addInputScalar`).
    pub fn input(&mut self, name: &str, initial: f64, description: &str) -> VarRef {
        self.inputs.register_scalar(name, initial, description)
    }

    /// Registers a vector input (Swift `addInputVector`).
    pub fn input_vector(&mut self, name: &str, rows: usize, initial: &[f64], description: &str) -> VarRef {
        self.inputs.register_vector(name, rows, initial, description)
    }

    /// Registers a matrix input (Swift `addInputMatrix`).
    pub fn input_matrix(&mut self, name: &str, rows: usize, cols: usize, initial: &[Vec<f64>], desc: &str) -> VarRef {
        self.inputs.register_matrix(name, rows, cols, initial, desc)
    }

    /// Registers a zero input by shape (Swift `addInput`).
    pub fn add_input(&mut self, name: &str, rows: usize, cols: usize, description: &str) -> VarRef {
        match unified(rows, cols) {
            VarKind::Scalar => self.input(name, 0.0, description),
            VarKind::Vector => self.input_vector(name, rows, &[], description),
            VarKind::Matrix => self.input_matrix(name, rows, cols, &[], description),
        }
    }

    /// Registers a scalar output (Swift `addOutputScalar`).
    pub fn output(&mut self, name: &str, initial: f64, description: &str) -> VarRef {
        self.outputs.register_scalar(name, initial, description)
    }

    /// Registers a vector output (Swift `addOutputVector`).
    pub fn output_vector(&mut self, name: &str, rows: usize, initial: &[f64], description: &str) -> VarRef {
        self.outputs.register_vector(name, rows, initial, description)
    }

    /// Registers a matrix output (Swift `addOutputMatrix`).
    pub fn output_matrix(&mut self, name: &str, rows: usize, cols: usize, initial: &[Vec<f64>], desc: &str) -> VarRef {
        self.outputs.register_matrix(name, rows, cols, initial, desc)
    }

    /// Registers a zero output by shape (Swift `addOutput`).
    pub fn add_output(&mut self, name: &str, rows: usize, cols: usize, description: &str) -> VarRef {
        match unified(rows, cols) {
            VarKind::Scalar => self.output(name, 0.0, description),
            VarKind::Vector => self.output_vector(name, rows, &[], description),
            VarKind::Matrix => self.output_matrix(name, rows, cols, &[], description),
        }
    }

    /// Re-binding a state or derivative replaces the old binding and moves it to the end of the packing order
    /// (Swift `recordStateBinding`: by name; a name has one slot for life, so by handle is the same).
    fn bind(&mut self, state: VarRef, der: VarRef, kind: VarKind) -> (VarRef, VarRef) {
        self.bindings.retain(|b| b.state != state && b.der != der);
        self.bindings.push(StateBinding { state, der, kind });
        (state, der)
    }

    /// Registers a scalar state and its derivative, the derivative starting at 0 (Swift `addStateScalar`).
    pub fn state(&mut self, state: &str, der: &str, initial: f64, description: &str) -> (VarRef, VarRef) {
        let s = self.states.register_scalar(state, initial, description);
        let d = self.ders.register_scalar(der, 0.0, description);
        self.bind(s, d, VarKind::Scalar)
    }

    /// Registers a vector state and its zero derivative (Swift `addStateVector`).
    pub fn state_vector(
        &mut self,
        state: &str,
        der: &str,
        rows: usize,
        initial: &[f64],
        desc: &str,
    ) -> (VarRef, VarRef) {
        let s = self.states.register_vector(state, rows, initial, desc);
        let d = self.ders.register_vector(der, rows, &[], desc);
        self.bind(s, d, VarKind::Vector)
    }

    /// Registers a matrix state and its zero derivative (Swift `addStateMatrix`).
    pub fn state_matrix(
        &mut self,
        state: &str,
        der: &str,
        (rows, cols): (usize, usize),
        initial: &[Vec<f64>],
        desc: &str,
    ) -> (VarRef, VarRef) {
        let s = self.states.register_matrix(state, rows, cols, initial, desc);
        let d = self.ders.register_matrix(der, rows, cols, &[], desc);
        self.bind(s, d, VarKind::Matrix)
    }

    /// Registers a zero state by shape (Swift `addState`).
    pub fn add_state(&mut self, state: &str, der: &str, rows: usize, cols: usize, desc: &str) -> (VarRef, VarRef) {
        match unified(rows, cols) {
            VarKind::Scalar => self.state(state, der, 0.0, desc),
            VarKind::Vector => self.state_vector(state, der, rows, &[], desc),
            VarKind::Matrix => self.state_matrix(state, der, (rows, cols), &[], desc),
        }
    }

    /// Marks the system discrete-time (Swift `setDiscrete`).
    pub fn set_discrete(&mut self, discrete: bool) {
        self.discrete = discrete;
    }

    /// Whether the system is discrete-time.
    pub fn is_discrete(&self) -> bool {
        self.discrete
    }

    /// Next discrete update time in seconds.
    pub fn next_update(&self) -> f64 {
        self.next_update
    }

    /// Schedules the next discrete update (Swift `setNextUpdate`).
    pub fn set_next_update(&mut self, t: f64) {
        self.next_update = t;
    }

    /// Swift `packVariables`: per binding, in order, the value of its registered kind; a scalar that is no longer
    /// a scalar packs as 0.0, a vector or matrix that changed kind packs as nothing (caught by the caller's
    /// length check). Discrete systems pack nothing.
    fn pack(&self, set: &VariableSet, ders: bool, out: &mut Vec<f64>) {
        if self.discrete {
            return;
        }
        for b in &self.bindings {
            let r = if ders { b.der } else { b.state };
            match b.kind {
                VarKind::Scalar => out.push(set.get_scalar(r).unwrap_or(0.0)),
                VarKind::Vector => out.extend_from_slice(set.get_vector(r).unwrap_or(&[])),
                VarKind::Matrix => out.extend_from_slice(set.get_matrix(r).unwrap_or(&[])),
            }
        }
    }

    /// Appends the continuous state values (Swift `packStates`).
    pub fn pack_states(&self, out: &mut Vec<f64>) {
        self.pack(&self.states, false, out);
    }

    /// Appends the derivative values (Swift `packDerivatives`).
    pub fn pack_ders(&self, out: &mut Vec<f64>) {
        self.pack(&self.ders, true, out);
    }

    /// Swift `unpackStates`: per binding, takes as many values as the state holds now; stops silently when `x`
    /// runs out. A state whose kind changed is skipped but its values are consumed, as Swift's `try?` does.
    pub fn unpack_states(&mut self, x: &[f64], offset: &mut usize) {
        if self.discrete {
            return;
        }
        for b in &self.bindings {
            let len = match (b.kind, self.states.shape(b.state)) {
                (VarKind::Scalar, _) => 1,
                (kind, Some(shape)) if shape.kind() == kind => shape.len(),
                _ => 0,
            };
            let Some(chunk) = x.get(*offset..offset.saturating_add(len)) else {
                return;
            };
            // A kind mismatch here is Swift's ignored `try?`; the values are consumed either way.
            let _ = match b.kind {
                VarKind::Scalar => self.states.set_scalar(b.state, chunk[0]),
                VarKind::Vector => self.states.set_vector(b.state, chunk),
                VarKind::Matrix => self.states.set_matrix(b.state, chunk),
            };
            *offset += len;
        }
    }

    /// Copies each derivative into its state for discrete systems (Swift `copyDiscreteDerToState`): per binding of
    /// its kind; a mismatching kind or length is skipped, as Swift's `try?`.
    pub fn copy_discrete_der_to_state(&mut self) {
        for b in &self.bindings {
            let _ = match b.kind {
                VarKind::Scalar => match self.ders.get_scalar(b.der) {
                    Ok(v) => self.states.set_scalar(b.state, v),
                    Err(e) => Err(e),
                },
                VarKind::Vector => match self.ders.get_vector(b.der) {
                    Ok(v) => self.states.set_vector(b.state, v),
                    Err(e) => Err(e),
                },
                VarKind::Matrix => match self.ders.get_matrix(b.der) {
                    Ok(v) => self.states.set_matrix(b.state, v),
                    Err(e) => Err(e),
                },
            };
        }
    }

    /// Combined revision of the four sets and the parameters.
    pub fn value_revision(&self) -> u64 {
        self.inputs
            .revision()
            .wrapping_add(self.outputs.revision())
            .wrapping_add(self.states.revision())
            .wrapping_add(self.ders.revision())
            .wrapping_add(self.pars.revision())
    }

    /// Resolves a connection source: `outputs → states → ders` (Swift `resolveSourceVariableSet`).
    pub fn source_set(&self, name: &str) -> Option<&VariableSet> {
        [&self.outputs, &self.states, &self.ders]
            .into_iter()
            .find(|s| s.contains(name))
    }

    /// Resolves a store source: `outputs → states → ders → inputs` (Swift `resolveStoreVariableSet`).
    pub fn store_set(&self, name: &str) -> Option<&VariableSet> {
        [&self.outputs, &self.states, &self.ders, &self.inputs]
            .into_iter()
            .find(|s| s.contains(name))
    }
}
