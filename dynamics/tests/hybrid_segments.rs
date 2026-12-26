// Copyright (c) 2026 the Sarita project authors

//! Horizons of unequal length against one long horizon, and the grid arithmetic.
//!
//! | Split points | Solvers | Result |
//! | :- | :- | :- |
//! | grid points | RK4, CK54 | bit for bit: same segments, no carried stage, the step size carried in the stepper |
//! | grid points | DP5 | bit for bit when the derivative does not read the time, and otherwise with one exception: the long run's FSAL stage is `f(x, t + h)`, the split run's first stage `f(x, t1)`; they differ only where `t + (t1 − t) ≠ t1`, which needs a clipped step starting before `t1 / 2` (Sterbenz), so only near time 0 |
//! | between grid points | all | not equal: other step sequences. Bound asserted: `|Δx| ≤ 1e-9` (RK4) and `≤ 1e-6` (CK54, DP5 at default tolerances) per state over 1 s of Van der Pol; measured at most 2e-11 (RK4), 1.2e-14 (CK54), 4.7e-15 (DP5) |
//!
//! Each run follows the bridge's sequence: after each horizon, observe the end if it is a grid point.

use sarita_sim_dynamics::hybrid::{ceil_micros, nearest_micros};
use sarita_sim_dynamics::library::VanDerPol;
use sarita_sim_dynamics::{DynError, HybridGrid, HybridStepper, LeafSystem, Simulation, Solver, SystemId};

const END: i64 = 1_000_000;

/// Van der Pol over `(0, END]` on a 10 ms grid, cut into horizons at `cuts`; the final states, every stored
/// sample and time, and the step size.
fn run(solver: Solver, cuts: &[i64]) -> Result<(Vec<f64>, Vec<u64>), DynError> {
    let mut sim = Simulation::new();
    let id: SystemId = sim.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim.model_mut().store_all(id)?;
    sim.model_mut().add_root(id, None)?;
    let grid = HybridGrid::new(0, 10_000)?;
    let model = sim.begin_hybrid_run(0, grid)?;
    let mut stepper = HybridStepper::new(solver, 0.01);
    sim.observe_sample(&model, 0, grid)?;
    let mut last = 0;
    let mut start = 0;
    for &end in cuts.iter().chain([END].iter()) {
        let c = sim.integrate_hybrid_horizon(&model, start, end, grid, &mut stepper, &mut last)?;
        assert!(c.is_none());
        if let Some(k) = grid.sample_index(end).filter(|&k| k > last) {
            sim.observe_sample(&model, end, grid)?;
            last = k;
        }
        start = end;
    }
    let m = sim.model();
    let states = vec![m.leaf(id)?.states.get_scalar("x")?, m.leaf(id)?.states.get_scalar("y")?];
    let mut bits = vec![stepper.step_size().to_bits(), sim.time().to_bits()];
    for name in ["x", "y", "dx", "dy"] {
        bits.extend(m.results(id)?.series(name)?.iter().map(|v| v.to_bits()));
    }
    bits.extend(m.results(id)?.times().iter().map(|v| v.to_bits()));
    Ok((states, bits))
}

fn solvers() -> [Solver; 3] {
    [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5()]
}

#[test]
fn horizons_split_at_grid_points_equal_one_long_horizon_bit_for_bit() -> Result<(), DynError> {
    for solver in solvers() {
        let long = run(solver, &[])?;
        for cuts in [&[300_000, 700_000][..], &[10_000, 20_000, 990_000], &[500_000]] {
            assert_eq!(run(solver, cuts)?.1, long.1, "{} cut at {cuts:?}", solver.name());
        }
    }
    Ok(())
}

#[test]
fn horizons_split_between_grid_points_stay_within_the_documented_bound() -> Result<(), DynError> {
    for (solver, bound) in [
        (Solver::rk4(), 1e-9),
        (Solver::cash_karp(), 1e-6),
        (Solver::dormand_prince5(), 1e-6),
    ] {
        let long = run(solver, &[])?;
        for cuts in [&[35_000, 72_500][..], &[1, 999_999], &[123_457, 123_458, 654_321]] {
            let split = run(solver, cuts)?;
            let worst = long
                .0
                .iter()
                .zip(&split.0)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            println!("{} cut at {cuts:?}: max |Δx| = {worst:e}", solver.name());
            assert!(
                worst <= bound,
                "{} cut at {cuts:?}: {worst:e} > {bound:e}",
                solver.name()
            );
        }
    }
    Ok(())
}

#[test]
fn grid_arithmetic_follows_swift() -> Result<(), DynError> {
    assert!(HybridGrid::new(0, 0).is_err() && HybridGrid::new(5, -1).is_err());
    let g = HybridGrid::new(1_000, 100_000)?;
    assert_eq!(
        (g.origin_micros(), g.interval_micros(), g.interval_seconds()),
        (1_000, 100_000, 0.1)
    );
    assert_eq!(g.sample_index(301_000), Some(3));
    assert_eq!(g.sample_index(301_001), None);
    assert_eq!(g.sample_index(999), None, "before the origin");
    assert_eq!(g.seconds(301_000), 0.001 + 3.0 * 0.1, "grid points: origin + k·Δ");
    assert_eq!(g.seconds(301_001), 301_001.0 / 1e6, "elsewhere µs / 1e6");
    assert_eq!(g.first_sample_after(0)?, 0);
    assert_eq!(g.first_sample_after(1_000)?, 1);
    assert_eq!(g.first_sample_after(100_999)?, 1);
    assert_eq!(g.first_sample_after(101_000)?, 2);
    assert_eq!(g.micros_of_sample(2)?, 201_000);
    assert!(
        g.micros_of_sample(i64::MAX / 2).is_err(),
        "overflow is an error, Swift traps"
    );
    assert!(HybridGrid::new(i64::MIN, 1)?.first_sample_after(1).is_err());
    // nearestMicros: NaN is an error; ±∞ and negatives as Swift.
    assert!(matches!(
        nearest_micros(f64::NAN),
        Err(DynError::InvalidConfiguration(_))
    ));
    assert_eq!(nearest_micros(f64::INFINITY)?, i64::MAX);
    assert_eq!(nearest_micros(f64::NEG_INFINITY)?, 0);
    assert_eq!(nearest_micros(-1.0)?, 0);
    assert_eq!(nearest_micros(0.0000025)?, 3, "half away from zero");
    assert!(nearest_micros(1e300).is_err());
    // ceilMicros: within 1 ns of a µs counts as that µs.
    assert_eq!(ceil_micros(0.1)?, 100_000);
    assert_eq!(ceil_micros(0.1 + 5e-10)?, 100_000);
    assert_eq!(ceil_micros(0.1 + 2e-9)?, 100_001);
    assert_eq!(ceil_micros(-0.0000015)?, -1);
    assert!(ceil_micros(f64::NAN).is_err() && ceil_micros(1e300).is_err());
    let s = HybridStepper::new(Solver::rk4(), 0.0);
    assert_eq!(s.step_size(), 1e-9, "max(initial, 1e-9)");
    assert_eq!(HybridStepper::resuming(Solver::rk4(), 0.0).step_size(), 0.0);
    Ok(())
}

/// `x' = −x (1 + t)`: a derivative that reads the time.
struct TimedDecay {
    x: sarita_sim_dynamics::VarRef,
    dx: sarita_sim_dynamics::VarRef,
}

impl sarita_sim_dynamics::Dynamics for TimedDecay {
    fn type_name(&self) -> &str {
        "TimedDecay"
    }

    fn do_step(&mut self, d: &mut sarita_sim_dynamics::LeafData, t: f64) -> Result<(), DynError> {
        let x = d.states.get(self.x);
        d.ders.set(self.dx, -x * (1.0 + t))
    }
}

/// A difference needs a clipped step that starts before half its end (otherwise `t + (t1 − t)` is exactly `t1`,
/// Sterbenz),
/// so on a grid away from the first segment a time-dependent model splits bit for bit too.
#[test]
fn time_dependent_model_splits_at_grid_points_bit_for_bit() -> Result<(), DynError> {
    let run = |cuts: &[i64]| -> Result<Vec<u64>, DynError> {
        let mut sim = Simulation::new();
        let id = sim.model_mut().insert_leaf(LeafSystem::new(|d| {
            let (x, dx) = d.state("x", "dx", 1.0, "");
            TimedDecay { x, dx }
        }));
        sim.model_mut().store(id, "x")?;
        sim.model_mut().add_root(id, None)?;
        let grid = HybridGrid::new(0, 10_000)?;
        let model = sim.begin_hybrid_run(0, grid)?;
        let mut stepper = HybridStepper::new(Solver::dormand_prince5(), 0.01);
        let (mut last, mut start) = (0, 0);
        sim.observe_sample(&model, 0, grid)?;
        for &end in cuts.iter().chain([END].iter()) {
            sim.integrate_hybrid_horizon(&model, start, end, grid, &mut stepper, &mut last)?;
            if let Some(k) = grid.sample_index(end).filter(|&k| k > last) {
                sim.observe_sample(&model, end, grid)?;
                last = k;
            }
            start = end;
        }
        let r = sim.model().results(id)?;
        Ok(r.series("x")?.iter().chain(r.times()).map(|v| v.to_bits()).collect())
    };
    assert_eq!(run(&[300_000, 700_000])?, run(&[])?);
    Ok(())
}
