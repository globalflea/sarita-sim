// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Discrete-time library systems: `LogisticMap` and
//! `DiscretePID`, with Swift's registration order, defaults, schedule and arithmetic order. `ReadTextInput`, the
//! third system of that Swift file, is in `read_text.rs`.

use crate::error::DynError;
use crate::leaf::LeafData;
use crate::math::swift_max;
use crate::system::Dynamics;
use crate::vars::VarRef;

/// Swift `rawStep.isFinite ? max(rawStep, 1e-9) : fallback`.
fn step_of(raw: f64, fallback: f64) -> f64 {
    if raw.is_finite() {
        swift_max(raw, 1e-9)
    } else {
        fallback
    }
}

/// Discrete-time logistic map `x[k+1] = r x[k] (1 − x[k])`, updated every `stepsize` seconds (`LogisticMap.cpp`).
pub struct LogisticMap {
    stepsize: VarRef,
    r: VarRef,
    x: VarRef,
    xnext: VarRef,
}

impl LogisticMap {
    /// Swift `LogisticMap.docs`.
    pub const DOCS: &'static str = "Discrete-time logistic map difference equation.";

    /// Registers the variables on `d` (Swift `init`): discrete, first update at 1 s.
    pub fn build(d: &mut LeafData) -> Self {
        let stepsize = d.input("stepsize", 1.0, "stepsize for the controller");
        let r = d.input("r", 2.0, "coefficient");
        let (x, xnext) = d.state("x", "xnext", 0.0, "Integrated part");
        d.set_discrete(true);
        d.set_next_update(1.0);
        Self { stepsize, r, x, xnext }
    }
}

impl Dynamics for LogisticMap {
    fn type_name(&self) -> &str {
        "LogisticMap"
    }

    fn pre_sim(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        let raw = d.inputs.get(self.stepsize);
        d.set_next_update(step_of(raw, 1.0));
        Ok(())
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        let r = d.inputs.get(self.r);
        let x = d.states.get(self.x);
        let step = step_of(d.inputs.get(self.stepsize), 1.0);
        d.ders.set(self.xnext, r * x * (1.0 - x))?;
        d.set_next_update(time + step);
        Ok(())
    }
}

/// Discrete-time PID controller with output saturation `plim` and anti-windup (`DiscretePID.cpp`).
pub struct DiscretePID {
    stepsize: VarRef,
    p: VarRef,
    plim: VarRef,
    i: VarRef,
    d: VarRef,
    antiwindup: VarRef,
    insig: VarRef,
    refsig: VarRef,
    dsig: VarRef,
    i_part: VarRef,
    d_i_part: VarRef,
    outsig: VarRef,
}

impl DiscretePID {
    /// Swift `DiscretePID.docs`.
    pub const DOCS: &'static str = "Discrete-time PID controller with output saturation and anti-windup.";

    /// Registers the variables on `data` (Swift `init`): discrete, first update at 0.5 s.
    pub fn build(data: &mut LeafData) -> Self {
        let stepsize = data.input("stepsize", 0.5, "stepsize for the controller");
        let p = data.input("p", 1.0, "Proportial constant");
        let plim = data.input("plim", 1.0, "Limit for the proportional part of the error");
        let i = data.input("i", 0.0, "Integration constant");
        let d = data.input("d", 0.0, "Derivative constant");
        let antiwindup = data.input("antiwindup", 0.0, "Antiwindup (1=active, 0=Inactive)");
        let insig = data.input("insig", 0.0, "Input signal");
        let refsig = data.input("refsig", 0.0, "Set signal");
        let dsig = data.input("dsig", 0.0, "Derivative of input signal");
        let (i_part, d_i_part) = data.state("iPart", "dIPart", 0.0, "Integrated part");
        let outsig = data.output("outsig", 0.0, "Control signal coming from the controller");
        data.set_discrete(true);
        data.set_next_update(0.5);
        Self {
            stepsize,
            p,
            plim,
            i,
            d,
            antiwindup,
            insig,
            refsig,
            dsig,
            i_part,
            d_i_part,
            outsig,
        }
    }
}

impl Dynamics for DiscretePID {
    fn type_name(&self) -> &str {
        "DiscretePID"
    }

    fn pre_sim(&mut self, data: &mut LeafData) -> Result<(), DynError> {
        let raw = data.inputs.get(self.stepsize);
        data.set_next_update(step_of(raw, 0.5));
        Ok(())
    }

    fn do_step(&mut self, data: &mut LeafData, time: f64) -> Result<(), DynError> {
        let inp = &data.inputs;
        let err = inp.get(self.refsig) - inp.get(self.insig);
        let (p, i, d) = (inp.get(self.p), inp.get(self.i), inp.get(self.d));
        let (plim, antiwindup) = (inp.get(self.plim), inp.get(self.antiwindup));
        let i_part = data.states.get(self.i_part);
        let dsig = inp.get(self.dsig);
        let v = p * err + i_part * i + dsig * d;
        let (out, next) = if v >= plim {
            (plim, i_part + err * antiwindup)
        } else if v <= -plim {
            (-plim, i_part + err * antiwindup)
        } else {
            (v, i_part + err)
        };
        data.outputs.set(self.outsig, out)?;
        data.ders.set(self.d_i_part, next)?;
        let step = step_of(data.inputs.get(self.stepsize), 0.5);
        data.set_next_update(time + step);
        Ok(())
    }
}
