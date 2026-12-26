// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! `RigidBody` (`RigidBody.cpp`): a rigid body in 3D with
//! the ZYX Euler rotation matrix corrected (the C++ matrix is kept behind
//! [`RigidBody::use_exact_euler_matrix`]). Swift's registration order, defaults, mass guard and arithmetic order.

use super::adders::elements;
use crate::error::DynError;
use crate::leaf::LeafData;
use crate::math;
use crate::system::Dynamics;
use crate::vars::VarRef;

/// Rigid body: position (global), velocity (body), attitude and rotational velocity driven by force and moment.
pub struct RigidBody {
    /// `true` (default): the exact orthogonal ZYX Euler matrix; `false`: the C++ matrix.
    pub use_exact_euler_matrix: bool,
    force: VarRef,
    moment: VarRef,
    mass: VarRef,
    d_pos: VarRef,
    velocity: VarRef,
    d_velocity: VarRef,
    attitude: VarRef,
    d_att: VarRef,
    rotation_vel: VarRef,
    d_rotation_vel: VarRef,
}

impl RigidBody {
    /// Swift `RigidBody.docs`.
    pub const DOCS: &'static str = "System representing a rigid body in 3D";

    /// Registers the variables on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        let zero = [0.0; 3];
        let force = d.input_vector("force", 3, &zero, "Force applied to the body, in body coordinates");
        let moment = d.input_vector("moment", 3, &zero, "Moment applied to the body, in body coordinates");
        let mass = d.input("mass", 1.0, "The total mass of the body");
        d.input_vector("cog", 3, &zero, "Center of gravity of the body");
        let (_, d_pos) = d.state_vector(
            "position",
            "d_pos",
            3,
            &zero,
            "Position of the body in global coordinates",
        );
        let (velocity, d_velocity) = d.state_vector(
            "velocity",
            "d_velocity",
            3,
            &zero,
            "Velocity of the body in local coordinates",
        );
        let (attitude, d_att) = d.state_vector("attitude", "d_att", 3, &zero, "Attitude of the body");
        let (rotation_vel, d_rotation_vel) = d.state_vector(
            "rotation_vel",
            "d_rotation_vel",
            3,
            &zero,
            "Rotational velocity of the body",
        );
        Self {
            use_exact_euler_matrix: true,
            force,
            moment,
            mass,
            d_pos,
            velocity,
            d_velocity,
            attitude,
            d_att,
            rotation_vel,
            d_rotation_vel,
        }
    }

    /// `a × b` (Swift `crossProduct`).
    pub fn cross_product(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    /// Body-to-global ZYX Euler rotation matrix, rows (Swift `rotmatToGlobal`); `exact == false` gives the C++
    /// matrix, whose `r11` and `r12` are wrong.
    pub fn rotmat_to_global(phi: f64, theta: f64, psi: f64, exact: bool) -> [[f64; 3]; 3] {
        let (c_phi, s_phi) = (math::cos(phi), math::sin(phi));
        let (c_theta, s_theta) = (math::cos(theta), math::sin(theta));
        let (c_psi, s_psi) = (math::cos(psi), math::sin(psi));
        let r11 = if exact {
            c_psi * c_phi + s_psi * s_theta * s_phi
        } else {
            c_psi * c_phi + s_phi * s_theta * s_phi
        };
        let r12 = if exact {
            s_psi * s_theta * c_phi - c_psi * s_phi
        } else {
            s_theta * s_psi * c_phi
        };
        [
            [
                c_psi * c_theta,
                c_psi * s_theta * s_phi - s_psi * c_phi,
                s_psi * s_phi + c_psi * c_phi * s_theta,
            ],
            [s_psi * c_theta, r11, r12],
            [-s_theta, c_theta * s_phi, c_theta * c_phi],
        ]
    }

    /// `v` from body to global coordinates with the current attitude (Swift `toGlobal`).
    pub fn to_global(&self, d: &LeafData, v: [f64; 3]) -> Result<[f64; 3], DynError> {
        let att: [f64; 3] = elements(&d.states, self.attitude)?;
        let r = Self::rotmat_to_global(att[0], att[1], att[2], self.use_exact_euler_matrix);
        Ok([
            r[0][0] * v[0] + r[0][1] * v[1] + r[0][2] * v[2],
            r[1][0] * v[0] + r[1][1] * v[1] + r[1][2] * v[2],
            r[2][0] * v[0] + r[2][1] * v[1] + r[2][2] * v[2],
        ])
    }
}

/// Swift's mass guard: a finite mass of magnitude above 1e-12, else ±1e-12 by sign (NaN: +1e-12).
fn guarded_mass(raw: f64) -> f64 {
    if raw.is_finite() && raw.abs() > 1e-12 {
        raw
    } else if raw < 0.0 {
        -1e-12
    } else {
        1e-12
    }
}

impl Dynamics for RigidBody {
    fn type_name(&self) -> &str {
        "RigidBody"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let force: [f64; 3] = elements(&d.inputs, self.force)?;
        let moment: [f64; 3] = elements(&d.inputs, self.moment)?;
        let mass = guarded_mass(d.inputs.get(self.mass));
        let vel: [f64; 3] = elements(&d.states, self.velocity)?;
        let rot_vel: [f64; 3] = elements(&d.states, self.rotation_vel)?;
        let d_velocity = [force[0] / mass, force[1] / mass, force[2] / mass];
        d.ders.set_vector(self.d_velocity, &d_velocity)?;
        let d_pos = self.to_global(d, vel)?;
        d.ders.set_vector(self.d_pos, &d_pos)?;
        d.ders.set_vector(self.d_att, &rot_vel)?;
        d.ders.set_vector(self.d_rotation_vel, &moment)
    }
}
