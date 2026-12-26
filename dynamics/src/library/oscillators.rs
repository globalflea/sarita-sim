// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Oscillator and signal systems: `VanDerPol`, `PyVanDerPol`,
//! `MassSpringDamper`, `PyMassSpringDamper`, `PredatorPrey`, `SquareWave`, with Swift's registration order,
//! defaults and arithmetic order.

use crate::error::DynError;
use crate::leaf::LeafData;
use crate::math;
use crate::system::{Dynamics, PYTHON_MODULE, Variant};
use crate::vars::VarRef;

/// Van der Pol oscillator, `y' = x`, `x' = a x (b − y²) − y` (`VanDerPol.cpp`).
pub struct VanDerPol {
    a: VarRef,
    b: VarRef,
    x: VarRef,
    y: VarRef,
    dx: VarRef,
    dy: VarRef,
}

impl VanDerPol {
    /// Swift `VanDerPol.docs`.
    pub const DOCS: &'static str = "System representing the Van Der Pol oscillator\n\nTwo coupled states. The damping of x \
        depends on y: it adds energy while y^2 is below b and takes energy away above, with strength a.";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let a = d.input("a", 1.0, "Non-linear damping coefficient");
        let b = d.input("b", 1.0, "Scaling coefficient");
        let (x, dx) = d.state("x", "dx", 1.0, "Position coordinate");
        let (y, dy) = d.state("y", "dy", 0.0, "Position coordinate");
        Self { a, b, x, y, dx, dy }
    }
}

impl Dynamics for VanDerPol {
    fn type_name(&self) -> &str {
        "VanDerPol"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let (a, b) = (d.inputs.get(self.a), d.inputs.get(self.b));
        let (x, y) = (d.states.get(self.x), d.states.get(self.y));
        d.ders.set(self.dy, x)?;
        d.ders.set(self.dx, a * x * (b - y * y) - y)
    }
}

/// Swift `PyVanDerPol: VanDerPol`: the same model in the Python collection (type name stays `VanDerPol`).
pub fn py_van_der_pol(d: &mut LeafData) -> Variant<VanDerPol> {
    Variant::new(VanDerPol::build(d), "VanDerPol", PYTHON_MODULE)
}

/// Linear mass-spring-damper: `x1' = x2`, `x2' = (-k x1 - b x2 + f) / m` (`MassSpringDamper.cpp`).
pub struct MassSpringDamper {
    m: VarRef,
    b: VarRef,
    k: VarRef,
    f: VarRef,
    x1: VarRef,
    x2: VarRef,
    dx1: VarRef,
    dx2: VarRef,
    acceleration: VarRef,
}

impl MassSpringDamper {
    /// Swift `MassSpringDamper.docs`.
    pub const DOCS: &'static str = "System representing a damped spring with mass.";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let m = d.input("m", 100.0, "Mass");
        let b = d.input("b", 1.0, "Damping constant");
        let k = d.input("k", 50.0, "Spring constant");
        let f = d.input("f", 0.0, "External force acting on the mass");
        let (x1, dx1) = d.state("x1", "dx1", 1.0, "Position");
        let (x2, dx2) = d.state("x2", "dx2", 0.0, "Velocity");
        let acceleration = d.output("acceleration", 0.0, "Acceleration of the mass");
        Self {
            m,
            b,
            k,
            f,
            x1,
            x2,
            dx1,
            dx2,
            acceleration,
        }
    }

    /// Acceleration, 0 for a zero or non-finite mass (Swift `acceleration(mass:…)`).
    pub fn acceleration(mass: f64, damping: f64, stiffness: f64, force: f64, x1: f64, x2: f64) -> f64 {
        if !(mass.is_finite() && mass.abs() > 0.0) {
            return 0.0;
        }
        (-stiffness * x1 - damping * x2 + force) / mass
    }
}

impl Dynamics for MassSpringDamper {
    fn type_name(&self) -> &str {
        "MassSpringDamper"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let x1 = d.states.get(self.x1);
        let x2 = d.states.get(self.x2);
        d.ders.set(self.dx1, x2)?;
        let i = &d.inputs;
        let acc = Self::acceleration(i.get(self.m), i.get(self.b), i.get(self.k), i.get(self.f), x1, x2);
        d.outputs.set(self.acceleration, acc)?;
        d.ders.set(self.dx2, acc)
    }
}

/// Swift `PyMassSpringDamper`: states only, constants m = 100, b = 1, k = 50, f = 0 (a sibling class, not a
/// subclass of `MassSpringDamper`; type name `MassSpringDamper` in the Python collection).
pub struct PyMassSpringDamper {
    x1: VarRef,
    x2: VarRef,
    dx1: VarRef,
    dx2: VarRef,
}

impl PyMassSpringDamper {
    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let (x1, dx1) = d.state("x1", "dx1", 1.0, "Position");
        let (x2, dx2) = d.state("x2", "dx2", 0.0, "Velocity");
        Self { x1, x2, dx1, dx2 }
    }
}

impl Dynamics for PyMassSpringDamper {
    fn type_name(&self) -> &str {
        "MassSpringDamper"
    }

    fn module_name(&self) -> &str {
        PYTHON_MODULE
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let x1 = d.states.get(self.x1);
        let x2 = d.states.get(self.x2);
        d.ders.set(self.dx1, x2)?;
        d.ders
            .set(self.dx2, MassSpringDamper::acceleration(100.0, 1.0, 50.0, 0.0, x1, x2))
    }
}

/// Lotka–Volterra predator–prey, `x' = x(α − βy)`, `y' = −y(γ − δx)` (`PredatorPrey.cpp`, corrected:
/// the states start at 1 and 2).
pub struct PredatorPrey {
    inputs: [VarRef; 6], // alfa, beta, gamma, delta, x0, y0
    x: VarRef,
    y: VarRef,
    dx: VarRef,
    dy: VarRef,
}

impl PredatorPrey {
    /// Swift `PredatorPrey.docs`.
    pub const DOCS: &'static str = "Lotka-Volterra predator-prey biological interaction model.";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let inputs = [
            d.input("alfa", 1.5, "Exponential growth constant"),
            d.input("beta", 1.0, "Constand for rate of predation upon prey"),
            d.input("gamma", 3.0, "Loss rate of predators"),
            d.input("delta", 1.0, "Growth constant for predator population"),
            d.input("x0", 1.0, "Initial prey population"),
            d.input("y0", 2.0, "Initial predator population"),
        ];
        let (x, dx) = d.state("x", "dx", 1.0, "Number of Prey");
        let (y, dy) = d.state("y", "dy", 2.0, "Number of Predators");
        Self { inputs, x, y, dx, dy }
    }
}

impl Dynamics for PredatorPrey {
    fn type_name(&self) -> &str {
        "PredatorPrey"
    }

    /// Takes `x0`/`y0` as initial states when they were changed or the state still has its default.
    fn pre_sim(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        let [.., x0, y0] = self.inputs.map(|r| d.inputs.get(r));
        if x0 != 1.0 || d.states.get(self.x) == 1.0 {
            d.states.set(self.x, x0)?;
        }
        if y0 != 2.0 || d.states.get(self.y) == 2.0 {
            d.states.set(self.y, y0)?;
        }
        Ok(())
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let [alfa, beta, gamma, delta, ..] = self.inputs.map(|r| d.inputs.get(r));
        let (x, y) = (d.states.get(self.x), d.states.get(self.y));
        d.ders.set(self.dx, x * (alfa - beta * y))?;
        d.ders.set(self.dy, -y * (gamma - delta * x))
    }
}

/// Square wave: `amplitude` while `sin(t·freq + phaseRad) < 0`, else 0 (`SquareWave.cpp`).
pub struct SquareWave {
    amplitude: VarRef,
    freq: VarRef,
    phase: VarRef,
    signal: VarRef,
}

impl SquareWave {
    /// Swift `SquareWave.docs`.
    pub const DOCS: &'static str = "Periodic square wave signal generator.";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let amplitude = d.input("amplitude", 1.0, "Amplitude of the out-signal");
        let freq = d.input("freq", 1.0, "Frequency of the out-signal");
        let phase = d.input("phaseRad", 0.0, "Phase shift of the out-signal, in radians");
        let signal = d.output("signal", 0.0, "Square wave output signal");
        Self {
            amplitude,
            freq,
            phase,
            signal,
        }
    }
}

impl Dynamics for SquareWave {
    fn type_name(&self) -> &str {
        "SquareWave"
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        let sin_signal = math::sin(time * d.inputs.get(self.freq) + d.inputs.get(self.phase));
        let out = if sin_signal < 0.0 {
            d.inputs.get(self.amplitude)
        } else {
            0.0
        };
        d.outputs.set(self.signal, out)
    }
}
