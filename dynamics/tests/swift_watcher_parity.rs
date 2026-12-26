// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The Swift tests that need watchers, ported with Swift's expected values:
//! #15 Par `stateBreakComparisonsAndSimultaneousWatchers`, #31 Live `deadZoneHorizonTerminates` (20 cases), #36
//! Snap `jsonRoundTrip` (feature `serde`). Plus the watcher rules Swift's tests do not pin: every system compared,
//! fired watchers consumed, levels read without consuming, watchers in snapshots and their restore.

mod common;

use common::live_systems::WatchdogClock;
use sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper, VanDerPol};
use sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, SystemId};

fn last_time(sim: &Simulation, id: SystemId) -> Result<f64, DynError> {
    Ok(sim.model().results(id)?.times().last().copied().unwrap_or(0.0))
}

/// #15.
#[test]
fn state_break_comparisons_and_simultaneous_watchers() -> Result<(), DynError> {
    let mut sim1 = Simulation::new();
    let sys1 = sim1.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim1.model_mut().leaf_mut(sys1)?.add_break_greater("y", 1.0)?;
    sim1.model_mut().add_root(sys1, None)?;
    sim1.simulate(20.0, 0.01, Solver::rk4())?;
    assert!((last_time(&sim1, sys1)? - 0.79).abs() < 1e-12);

    let mut sim2 = Simulation::new();
    let sys2 = sim2.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim2.model_mut().leaf_mut(sys2)?.add_break_smaller("x", -1.0)?;
    sim2.model_mut().add_root(sys2, None)?;
    sim2.simulate(20.0, 0.01, Solver::rk4())?;
    assert!((last_time(&sim2, sys2)? - 2.52).abs() < 1e-12);

    // Simultaneous watchers on `a` and a sibling `b` both record at the break time.
    let mut sim3 = Simulation::new();
    let m = sim3.model_mut();
    let sys_a = m.insert_leaf(LeafSystem::new(VanDerPol::build));
    let sys_b = m.insert_leaf(LeafSystem::new(VanDerPol::build));
    m.store(sys_a, "y")?;
    m.store(sys_b, "y")?;
    m.leaf_mut(sys_a)?.add_break_greater("y", 1.0)?;
    m.leaf_mut(sys_a)?.add_break_greater("x", 1.0)?;
    m.add_root(sys_a, Some("a"))?;
    m.add_root(sys_b, Some("b"))?;
    sim3.simulate(20.0, 0.01, Solver::rk4())?;
    let m = sim3.model_mut();
    assert_eq!(m.results(sys_a)?.times().len(), m.results(sys_b)?.times().len());
    assert!(!m.leaf_mut(sys_a)?.do_comparison());
    Ok(())
}

/// #31: solvers × horizons whose last grid point lies in the old dead zone.
#[test]
fn dead_zone_horizon_terminates() -> Result<(), DynError> {
    let horizons = [
        (0.0, f64::from_bits(0x3d10_0000_0000_0000)),      // 2^-46
        (0.0, f64::from_bits(0x3d60_0000_0000_0000)),      // 2^-41
        (1_000.0, f64::from_bits(0x3d60_0000_0000_0000)),  // 2^-41
        (8_000.0, f64::from_bits(0x3d70_0000_0000_0000)),  // 2^-40
        (10_000.0, f64::from_bits(0x3d80_0000_0000_0000)), // 2^-39
    ];
    let solvers = [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5().with_dense_output(true),
        Solver::dormand_prince5().with_dense_output(false),
    ];
    for solver in solvers {
        for (base, gap) in horizons {
            let case = format!("{} dense={} t0={base} gap={gap:e}", solver.name(), solver.dense_output);
            let mut sim = Simulation::new();
            let clock = sim.model_mut().insert_leaf(LeafSystem::new(WatchdogClock::build));
            let limit = WatchdogClock::OBSERVATION_LIMIT;
            sim.model_mut()
                .leaf_mut(clock)?
                .add_break_greater("observations", limit)?;
            sim.model_mut().add_root(clock, None)?;
            if base > 0.0 {
                sim.simulate(base, base, Solver::rk4())?;
                assert!(sim.time() == base, "{case}");
            }
            let duration = 1.0 + gap;
            let end_time = base + duration;
            assert!(end_time - (base + 1.0) == gap, "{case}: the gap is representable");
            sim.simulate(duration, 0.5, solver)?;
            let m = sim.model();
            assert!(
                (m.behaviour::<WatchdogClock>(clock)?.observations as f64) < limit,
                "{case}"
            );
            assert!(sim.time() == end_time, "{case}: time {}", sim.time());
            let x = m.leaf(clock)?.states.get_scalar("x")?;
            assert!((x - end_time).abs() <= 1e-9, "{case}: x {x}");
        }
    }
    Ok(())
}

#[test]
fn every_system_is_compared_and_fired_watchers_are_consumed() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let a = m.insert_leaf(LeafSystem::new(VanDerPol::build));
    let b = m.insert_leaf(LeafSystem::new(VanDerPol::build));
    m.leaf_mut(a)?.add_break_greater("x", 1.0)?; // fires at the first step (x starts at 1 and rises)
    m.leaf_mut(a)?.add_break_greater("y", 100.0)?; // never fires
    m.leaf_mut(b)?.add_break_smaller("y", 0.5)?; // fires at once (y starts at 0)
    m.add_root(a, Some("a"))?;
    m.add_root(b, Some("b"))?;
    let mut levels = Vec::new();
    m.leaf(b)?.append_watcher_levels(&mut levels);
    assert_eq!(levels, [true], "levels are read without consuming");
    assert_eq!(m.leaf(b)?.watchers().len(), 1);
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    assert_eq!(sim.time(), 0.0, "b fired at the first observation");
    let m = sim.model();
    assert_eq!(
        m.leaf(a)?.watchers().len(),
        2,
        "a was compared too; neither of its watchers had fired at t = 0"
    );
    assert_eq!(m.leaf(b)?.watchers().len(), 0, "b's watcher is consumed");
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    assert!(
        (sim.time() - 0.1).abs() < 1e-15,
        "a's x watcher stops the next run at its first step"
    );
    assert_eq!(sim.model().leaf(a)?.watchers().description(0), Some(("y", 100.0, true)));
    let mut bare = LeafSystem::new(MassSpringDamper::build);
    assert!(matches!(
        bare.data_mut().add_break_greater("m", 1.0),
        Err(DynError::UnknownVariable(_))
    ));
    Ok(())
}

/// Watchers are part of a snapshot; restoring brings back the ones a run consumed, and the replay halts at the same
/// sample with the same bits.
#[test]
fn watchers_are_captured_restored_and_replayed() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let plant = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.store(plant, "x1")?;
    m.leaf_mut(plant)?.add_break_smaller("x1", 0.9)?;
    m.leaf_mut(plant)?.inputs.set_scalar("b", 50.0)?;
    m.add_root(plant, Some("plant"))?;
    let pid = m.insert_leaf(LeafSystem::new(DiscretePID::build));
    m.leaf_mut(pid)?.inputs.set_scalar("refsig", 1.0)?;
    m.add_root(pid, Some("pid"))?;
    m.connect(plant, "x1", pid, "insig")?;
    m.connect(pid, "outsig", plant, "f")?;
    sim.simulate(0.2, 0.1, Solver::dormand_prince5())?;
    let snap = sim.snapshot()?;
    assert_eq!(snap.systems.get("plant").map(|s| s.watchers.len()), Some(1));
    sim.simulate(50.0, 0.1, Solver::dormand_prince5())?;
    let first = (sim.time().to_bits(), sim.model().results(plant)?.series("x1")?.to_vec());
    assert!(
        sim.time() < 50.2 && sim.model().leaf(plant)?.watchers().is_empty(),
        "the watcher fired"
    );
    sim.restore(&snap)?;
    assert_eq!(sim.model().leaf(plant)?.watchers().len(), 1);
    assert_eq!(sim.snapshot()?, snap);
    sim.simulate(50.0, 0.1, Solver::dormand_prince5())?;
    let x1 = sim.model().results(plant)?.series("x1")?;
    assert_eq!(sim.time().to_bits(), first.0);
    assert!(x1.iter().zip(&first.1).all(|(a, b)| a.to_bits() == b.to_bits()) && x1.len() == first.1.len());
    Ok(())
}

#[cfg(feature = "serde")]
mod json {
    use super::*;
    use sarita_sim_dynamics::ExactF64;
    use sarita_sim_dynamics::snapshot::{SimSnapshot, WatcherSnapshot};

    /// #36: Swift's `makeLoop()`, `k = NaN`, a watcher at `+∞`.
    #[test]
    fn json_round_trip() -> Result<(), String> {
        let e = |e: DynError| e.to_string();
        let mut sim = Simulation::new();
        let m = sim.model_mut();
        let plant = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
        m.store(plant, "x1").map_err(e)?;
        m.leaf_mut(plant).map_err(e)?.inputs.set_scalar("b", 50.0).map_err(e)?;
        m.add_root(plant, Some("plant")).map_err(e)?;
        let pid = m.insert_leaf(LeafSystem::new(DiscretePID::build));
        for (name, v) in [("refsig", 1.0), ("plim", 400.0), ("i", 2.0), ("stepsize", 0.3)] {
            m.leaf_mut(pid).map_err(e)?.inputs.set_scalar(name, v).map_err(e)?;
        }
        m.store(pid, "outsig").map_err(e)?;
        m.add_root(pid, Some("pid")).map_err(e)?;
        m.connect(plant, "x1", pid, "insig").map_err(e)?;
        m.connect(pid, "outsig", plant, "f").map_err(e)?;
        let d = m.leaf_mut(plant).map_err(e)?;
        d.inputs.set_scalar("k", f64::NAN).map_err(e)?;
        d.add_break_greater("x1", f64::INFINITY).map_err(e)?;
        let snapshot = sim.snapshot().map_err(e)?;
        let text = serde_json::to_string(&snapshot).map_err(|e| e.to_string())?;
        let decoded: SimSnapshot = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(decoded, snapshot);
        let p = decoded.systems.get("plant").ok_or("plant")?;
        assert!(p.inputs.scalars.get("k").is_some_and(|k| k.value().is_nan()));
        let expected = WatcherSnapshot {
            variable: "x1".into(),
            threshold: ExactF64::new(f64::INFINITY),
            is_greater: true,
        };
        assert_eq!(p.watchers, vec![expected]);
        Ok(())
    }
}
