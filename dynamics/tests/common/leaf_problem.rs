// Copyright (c) 2026 the Sarita project authors

//! One leaf system as an `OdeProblem`, with Swift's `syncModel` order for a single continuous leaf (unpack,
//! `pre_step`, `do_step`), so a library system can be integrated by the solvers without the run loop.

use sarita_sim_dynamics::ode::{SolverWork, integrate};
use sarita_sim_dynamics::{DynError, LeafSystem, Observation, OdeProblem, Solver};

pub struct LeafProblem<'a> {
    pub leaf: &'a mut LeafSystem,
    /// Every observation `(t, x)`.
    pub observed: Vec<(f64, Vec<f64>)>,
    scratch: Vec<f64>,
}

impl<'a> LeafProblem<'a> {
    pub fn new(leaf: &'a mut LeafSystem) -> Self {
        Self {
            leaf,
            observed: Vec::new(),
            scratch: Vec::new(),
        }
    }

    fn sync(&mut self, x: &[f64], t: f64) -> Result<(), DynError> {
        let mut offset = 0;
        self.leaf.data_mut().unpack_states(x, &mut offset);
        self.leaf.pre_step()?;
        self.leaf.do_step(t)
    }
}

impl OdeProblem for LeafProblem<'_> {
    type Error = DynError;

    fn derivative(&mut self, x: &[f64], t: f64, dxdt: &mut [f64]) -> Result<(), DynError> {
        self.sync(x, t)?;
        self.scratch.clear();
        self.leaf.data().pack_ders(&mut self.scratch);
        if self.scratch.len() != dxdt.len() {
            return Err(DynError::DimensionMismatch(format!(
                "{} ders for {} states",
                self.scratch.len(),
                dxdt.len()
            )));
        }
        dxdt.copy_from_slice(&self.scratch);
        Ok(())
    }

    fn observe(&mut self, x: &mut [f64], t: f64) -> Result<Observation, DynError> {
        self.sync(x, t)?;
        self.leaf.post_step()?;
        self.observed.push((t, x.to_vec()));
        Ok(Observation::PROCEED)
    }
}

/// Integrates `leaf` from 0 to `end` and leaves the final state in it; returns the observations.
pub fn integrate_leaf(
    leaf: &mut LeafSystem,
    solver: Solver,
    end: f64,
    dt: f64,
) -> Result<Vec<(f64, Vec<f64>)>, DynError> {
    let mut x = Vec::new();
    leaf.data().pack_states(&mut x);
    let mut p = LeafProblem::new(leaf);
    integrate(&solver, &mut p, &mut x, 0.0, end, dt, &mut SolverWork::default())?;
    let observed = std::mem::take(&mut p.observed);
    let mut offset = 0;
    leaf.data_mut().unpack_states(&x, &mut offset);
    Ok(observed)
}
