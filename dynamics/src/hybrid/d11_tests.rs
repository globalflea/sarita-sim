// Copyright (c) 2026 the Sarita project authors

//! After a clipped dp5 step Swift takes the model as synchronised at the
//! segment end `t1`, but its last evaluation (`k7`) was at `t + h`, and `t + (t1 − t)` can miss `t1` by an ulp. The
//! watcher levels are then read from outputs computed at the wrong time. This unit test runs one horizon both ways
//! (Swift's behaviour by switching the fix off, which only this test can do) and shows that the bridge sees a
//! different result: Swift reports a crossing at `t1` whose watcher is not crossed at `t1`; the fix reaches `t1`.

use crate::error::DynError;
use crate::hybrid::{HorizonLimits, HorizonStatus, HybridGrid, HybridStepper};
use crate::leaf::LeafData;
use crate::ode::Solver;
use crate::sim::Simulation;
use crate::system::{Dynamics, LeafSystem};
use crate::vars::VarRef;

/// `x' = 0`; output `clock` is the evaluation time (a time-dependent output, the only kind a missed `t1` can affect).
struct Clock {
    dx: VarRef,
    clock: VarRef,
}

impl Dynamics for Clock {
    fn type_name(&self) -> &str {
        "Clock"
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        d.ders.set(self.dx, 0.0)?;
        d.outputs.set(self.clock, time)
    }
}

/// The horizon (7 µs, 15 µs] off a 1 s grid, one clipped dp5 step: `7e-6 + (15e-6 − 7e-6)` is one ulp above
/// `15e-6`. The watcher `clock > 15e-6` is not crossed at 15 µs.
fn run(resync_clipped: bool) -> Result<(HorizonStatus, f64), DynError> {
    let (start, end) = (7, 15);
    let (t0, t1) = (start as f64 / 1e6, end as f64 / 1e6);
    assert!(t0 + (t1 - t0) > t1, "the step's end misses t1");
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let id = m.insert_leaf(LeafSystem::new(|d| {
        let (_, dx) = d.state("x", "dx", 0.0, "");
        let clock = d.output("clock", 0.0, "");
        Clock { dx, clock }
    }));
    m.leaf_mut(id)?.add_break_greater("clock", t1)?;
    m.add_root(id, None)?;
    let grid = HybridGrid::new(0, 1_000_000)?;
    let model = sim.begin_hybrid_run(start, grid)?;
    sim.propagate_outputs(&model, start, grid)?;
    let mut stepper = HybridStepper::new(Solver::dormand_prince5(), 1.0);
    let mut horizon = sim.begin_horizon(&model, start, end, grid)?;
    horizon.resync_clipped = resync_clipped;
    let status = sim.advance_horizon(&model, &mut horizon, &mut stepper, &mut -1, HorizonLimits::default())?;
    let clock_now = sim.model().leaf(id)?.outputs.get_scalar("clock")?;
    Ok((status, clock_now))
}

#[test]
fn d11_changes_what_the_bridge_sees_and_the_fix_reaches_t1() -> Result<(), DynError> {
    let (swift, clock_at_report) = run(false)?;
    match &swift {
        HorizonStatus::Crossing(c) => {
            assert_eq!(c.micros, 15, "Swift: a crossing reported at t1");
            assert!(clock_at_report <= c.threshold, "yet the watcher is not crossed there");
        }
        other => {
            let msg = format!("Swift's behaviour should report a crossing, got {other:?}");
            return Err(DynError::InvalidConfiguration(msg));
        }
    }
    let (fixed, clock_at_end) = run(true)?;
    assert_eq!(fixed, HorizonStatus::Reached { micros: 15 });
    assert_eq!(clock_at_end, 15e-6, "synchronised at t1");
    Ok(())
}
