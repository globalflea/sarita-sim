// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift's snapshot tests translated statement by statement, plus exact
//! round trips over awkward values (NaN payloads, ±0, ±∞, subnormals; proptest is not available in this crate) and,
//! with the `serde` feature, Swift's JSON layout in both directions.

use sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper};
use sarita_sim_dynamics::{DynError, ExactF64, LeafSystem, SimSnapshot, Simulation, Solver, SystemId};

/// Swift `makeLoop()`: a plant and a discrete PID closing the loop.
fn make_loop() -> Result<(Simulation, SystemId, SystemId), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let plant = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.store(plant, "x1")?;
    m.leaf_mut(plant)?.inputs.set_scalar("b", 50.0)?;
    m.add_root(plant, Some("plant"))?;
    let pid = m.insert_leaf(LeafSystem::new(DiscretePID::build));
    let inputs = &mut m.leaf_mut(pid)?.inputs;
    inputs.set_scalar("refsig", 1.0)?;
    inputs.set_scalar("plim", 400.0)?;
    inputs.set_scalar("i", 2.0)?;
    inputs.set_scalar("stepsize", 0.3)?;
    m.store(pid, "outsig")?;
    m.add_root(pid, Some("pid"))?;
    m.connect(plant, "x1", pid, "insig")?;
    m.connect(pid, "outsig", plant, "f")?;
    Ok((sim, plant, pid))
}

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// What the replay must reproduce: plant times and `x1`, pid `outsig`, pid `iPart`.
fn trace(sim: &Simulation, plant: SystemId, pid: SystemId) -> Result<[Vec<u64>; 4], DynError> {
    let m = sim.model();
    Ok([
        bits(m.results(plant)?.times()),
        bits(m.results(plant)?.series("x1")?),
        bits(m.results(pid)?.series("outsig")?),
        vec![m.leaf(pid)?.states.get_scalar("iPart")?.to_bits()],
    ])
}

/// #35 Snap `restoreAndReplayIsExact`, for every solver (Swift runs the default, RK4).
#[test]
fn restore_and_replay_is_exact() -> Result<(), DynError> {
    let dp5_sparse = Solver::dormand_prince5().with_dense_output(false);
    for solver in [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
        dp5_sparse,
    ] {
        let (mut sim, plant, pid) = make_loop()?;
        sim.simulate(2.0, 0.1, solver)?;
        let snapshot = sim.snapshot()?;
        let time_at_snapshot = bits(sim.model().results(plant)?.times());
        sim.simulate(3.0, 0.1, solver)?;
        let original = trace(&sim, plant, pid)?;

        sim.restore(&snapshot)?;
        assert!(sim.time() == 2.0);
        assert_eq!(bits(sim.model().results(plant)?.times()), time_at_snapshot);
        assert_eq!(sim.snapshot()?, snapshot);

        sim.simulate(3.0, 0.1, solver)?;
        assert_eq!(trace(&sim, plant, pid)?, original, "{}", solver.name());
    }
    Ok(())
}

/// #37 Snap `mismatchedModelRejected`; a rejected restore changes nothing.
#[test]
fn mismatched_model_rejected() -> Result<(), DynError> {
    let (mut sim, _, _) = make_loop()?;
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    let snapshot = sim.snapshot()?;

    let mut other = Simulation::new();
    let msd = other.model_mut().insert_leaf(LeafSystem::new(MassSpringDamper::build));
    other.model_mut().add_root(msd, Some("plant"))?;
    assert!(matches!(
        other.restore(&snapshot),
        Err(DynError::InvalidConfiguration(_))
    ));

    let (mut fresh, _, _) = make_loop()?;
    let before = fresh.snapshot()?;
    assert!(matches!(
        fresh.restore(&snapshot),
        Err(DynError::InvalidConfiguration(_))
    ));
    assert_eq!(
        fresh.snapshot()?,
        before,
        "nothing restored, not even the systems checked first"
    );

    // Every other part of the fingerprint: a variable's name, a vector's length, a parameter, a watcher on a
    // variable that is no scalar output or state (`b` is an input).
    let edits: [fn(&mut SimSnapshot); 4] = [
        |s| {
            s.systems.get_mut("plant").map(|p| p.inputs.scalars.remove("b"));
        },
        |s| {
            s.systems
                .get_mut("pid")
                .map(|p| p.states.vectors.insert("iPart".into(), vec![]));
        },
        |s| {
            s.systems
                .get_mut("pid")
                .map(|p| p.parameters.strings.insert("x".into(), "y".into()));
        },
        |s| {
            let w = sarita_sim_dynamics::snapshot::WatcherSnapshot {
                variable: "b".into(),
                threshold: ExactF64::new(1.0),
                is_greater: true,
            };
            if let Some(p) = s.systems.get_mut("plant") {
                p.watchers.push(w);
            }
        },
    ];
    let before = sim.snapshot()?;
    for edit in edits {
        let mut bad = snapshot.clone();
        edit(&mut bad);
        assert!(sim.restore(&bad).is_err());
        assert_eq!(sim.snapshot()?, before);
    }
    Ok(())
}

/// Awkward bit patterns: quiet and signalling NaNs with payloads, ±0, ±∞, the smallest and largest subnormals, the
/// smallest normal, the largest finite value.
pub const AWKWARD: [u64; 12] = [
    0x7ff8_0000_0000_0000,
    0x7ff8_0000_0000_0001,
    0xfff8_dead_beef_0001,
    0x7ff0_0000_0000_0001,
    0x0000_0000_0000_0000,
    0x8000_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x0000_0000_0000_0001,
    0x800f_ffff_ffff_ffff,
    0x0010_0000_0000_0000,
    0x7fef_ffff_ffff_ffff,
];

/// Puts the awkward values into every kind of slot a snapshot holds (a scalar input, a state, a derivative, an
/// output, a vector and matrix parameter, the time, the next update).
fn awkward_model() -> Result<(Simulation, SystemId), DynError> {
    let (mut sim, plant, pid) = make_loop()?;
    sim.simulate(0.5, 0.1, Solver::rk4())?;
    let m = sim.model_mut();
    let d = m.leaf_mut(pid)?;
    let v = |i: usize| f64::from_bits(AWKWARD[i % AWKWARD.len()]);
    d.inputs.set_scalar("p", v(1))?;
    d.inputs.set_scalar("d", v(3))?;
    d.states.set_scalar("iPart", v(2))?;
    d.ders.set_scalar("dIPart", v(9))?;
    d.outputs.set_scalar("outsig", v(5))?;
    d.set_next_update(v(8));
    let p = &mut m.leaf_mut(plant)?.pars;
    p.register_vector("awkward", &AWKWARD.map(f64::from_bits), "");
    let rows: Vec<Vec<f64>> = AWKWARD
        .chunks(4)
        .map(|c| c.iter().map(|b| f64::from_bits(*b)).collect())
        .collect();
    p.register_matrix("awkward_rows", &rows, "");
    Ok((sim, pid))
}

#[test]
fn awkward_values_round_trip_exactly_through_snapshot_and_restore() -> Result<(), DynError> {
    let (mut sim, pid) = awkward_model()?;
    let snap = sim.snapshot()?;
    let s = snap.systems.get("pid").ok_or(DynError::UnknownSystem("pid".into()))?;
    assert_eq!(s.inputs.scalars.get("p"), Some(&ExactF64(AWKWARD[1])));
    assert_eq!(s.states.scalars.get("iPart"), Some(&ExactF64(AWKWARD[2])));
    assert_eq!(s.next_update_time, Some(ExactF64(AWKWARD[8])));
    // Overwrite them (a run would stop at the NaN connection), restore, and the same bits come back.
    let d = sim.model_mut().leaf_mut(pid)?;
    d.inputs.set_scalar("p", 1.0)?;
    d.inputs.set_scalar("d", 1.0)?;
    d.ders.set_scalar("dIPart", 1.0)?;
    d.set_next_update(1.0);
    sim.restore(&snap)?;
    assert_eq!(sim.snapshot()?, snap);
    let d = sim.model().leaf(pid)?;
    assert_eq!(d.inputs.get_scalar("p")?.to_bits(), AWKWARD[1]);
    assert_eq!(d.inputs.get_scalar("d")?.to_bits(), AWKWARD[3]);
    assert_eq!(d.ders.get_scalar("dIPart")?.to_bits(), AWKWARD[9]);
    assert_eq!(d.next_update().to_bits(), AWKWARD[8]);
    for b in AWKWARD {
        assert_eq!(ExactF64::new(f64::from_bits(b)).value().to_bits(), b);
    }
    Ok(())
}

#[cfg(feature = "serde")]
mod json {
    use super::*;

    /// Snapshots round-trip through JSON bit for bit, NaN payloads included (the watcher half of
    /// `jsonRoundTrip` is in `swift_watcher_parity.rs`).
    #[test]
    fn json_round_trip_is_exact() -> Result<(), String> {
        let (sim, _) = awkward_model().map_err(|e| e.to_string())?;
        let snap = sim.snapshot().map_err(|e| e.to_string())?;
        let text = serde_json::to_string(&snap).map_err(|e| e.to_string())?;
        let decoded: SimSnapshot = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(decoded, snap);
        assert!(
            text.contains(&format!("\"p\":{}", AWKWARD[1])),
            "bit patterns as JSON integers"
        );
        Ok(())
    }

    /// Swift's `JSONEncoder` shape: camelCase keys, `UInt64` bit patterns, `nextUpdateTime`
    /// omitted for composites, decodes, and Rust writes the same keys back.
    #[test]
    fn swift_codable_layout_decodes_and_encodes() -> Result<(), String> {
        let swift = r#"{"currentTime":4611686018427387904,"preSimCompletedPaths":["comp","comp/pid"],
          "systems":{"comp":{"inputs":{"scalars":{"u":0},"vectors":{},"matrices":{"m":[[9221120237041090561]]}},
            "outputs":{"scalars":{},"vectors":{"v":[9218868437227405312,18442240474082181120]},"matrices":{}},
            "states":{"scalars":{},"vectors":{},"matrices":{}},"ders":{"scalars":{},"vectors":{},"matrices":{}},
            "parameters":{"strings":{},"vectors":{},"matrices":{},"maps":{},"vectorMaps":{}},
            "store":{"historyLength":3,"storeInterval":0,"nextStoreTime":4607182418800017408},"watchers":[]},
          "comp/pid":{"inputs":{"scalars":{},"vectors":{},"matrices":{}},"outputs":{"scalars":{},"vectors":{},"matrices":{}},
            "states":{"scalars":{"iPart":9223372036854775808},"vectors":{},"matrices":{}},
            "ders":{"scalars":{},"vectors":{},"matrices":{}},
            "parameters":{"strings":{"f":"a.txt"},"vectors":{},"matrices":{},"maps":{"m":{"a":1}},"vectorMaps":{"w":{"a":[2]}}},
            "store":{"historyLength":0,"storeInterval":0,"nextStoreTime":0},
            "watchers":[{"variable":"x","threshold":9218868437227405312,"isGreater":false}],"nextUpdateTime":1}}}"#;
        let snap: SimSnapshot = serde_json::from_str(swift).map_err(|e| e.to_string())?;
        assert_eq!(snap.current_time.value(), 2.0);
        let comp = snap.systems.get("comp").ok_or("comp")?;
        assert_eq!(comp.next_update_time, None);
        assert!(comp.inputs.matrices.get("m").is_some_and(|m| m[0][0].value().is_nan()));
        assert_eq!(
            comp.outputs.vectors.get("v").map(|v| v[1].value()),
            Some(f64::NEG_INFINITY)
        );
        let pid = snap.systems.get("comp/pid").ok_or("pid")?;
        assert_eq!(
            pid.states.scalars.get("iPart").map(|x| x.value().to_bits()),
            Some((-0.0f64).to_bits())
        );
        assert_eq!(pid.next_update_time.map(ExactF64::value), Some(f64::from_bits(1)));
        assert!(
            pid.watchers
                .first()
                .is_some_and(|w| !w.is_greater && w.threshold.value() == f64::INFINITY)
        );
        let back: serde_json::Value = serde_json::to_value(&snap).map_err(|e| e.to_string())?;
        let original: serde_json::Value = serde_json::from_str(swift).map_err(|e| e.to_string())?;
        assert_eq!(back, original, "Rust writes Swift's keys and values");
        Ok(())
    }
}
