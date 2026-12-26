// Copyright (c) 2026 the Sarita project authors

//! Unit tests for the store and results: each shape, Swift's names and orders,
//! padding of late stores, kind and shape changes after storing, `storeAll` orders, intervals, the boundary
//! sample, rewinding with late stores and reserved capacity.

use sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim_dynamics::{
    BareSystem, DynError, Dynamics, LeafData, LeafSystem, PortValue, SetKind, Simulation, Solver, SystemId,
};

/// Outputs of every shape that follow time: `s = t`, `v = [t, 2t]`, `m = [[t, 0, 0], [0, 0, -t]]`.
struct Ramp;

impl Ramp {
    fn build(d: &mut LeafData) -> Self {
        d.output("s", 0.0, "");
        d.output_vector("v", 2, &[], "");
        d.output_matrix("m", 2, 3, &[], "");
        d.state("x", "dx", 0.0, "");
        d.input("u", 3.0, "");
        Ramp
    }
}

impl Dynamics for Ramp {
    fn type_name(&self) -> &str {
        "Ramp"
    }
    fn do_step(&mut self, d: &mut LeafData, t: f64) -> Result<(), DynError> {
        d.outputs.set_scalar("s", t)?;
        d.outputs.set_vector("v", &[t, 2.0 * t])?;
        d.outputs.set_matrix("m", &[t, 0.0, 0.0, 0.0, 0.0, -t])
    }
}

fn ramp_sim() -> Result<(Simulation, SystemId), DynError> {
    let mut sim = Simulation::new();
    let r = sim.model_mut().insert_leaf(LeafSystem::new(Ramp::build));
    sim.model_mut().add_root(r, None)?;
    Ok((sim, r))
}

#[test]
fn every_shape_is_one_contiguous_series_with_swift_names() -> Result<(), DynError> {
    let (mut sim, r) = ramp_sim()?;
    let m = sim.model_mut();
    for n in ["m", "v", "s", "x", "u", "v"] {
        m.store(r, n)?;
    }
    sim.simulate(0.2, 0.1, Solver::rk4())?;
    let res = sim.model().results(r)?;
    assert_eq!(res.len(), 3);
    assert_eq!(res.series("time")?, res.times());
    assert_eq!(res.series("s")?, res.times());
    assert_eq!(res.vector_series("v")?, &[0.0, 0.0, 0.1, 0.2, 0.2, 0.4]);
    assert_eq!(
        res.vector_rows("v")?,
        vec![vec![0.0, 0.0], vec![0.1, 0.2], vec![0.2, 0.4]]
    );
    assert_eq!(res.matrix_series("m")?.len(), 3 * 6);
    assert_eq!(res.matrices("m")?[2], vec![vec![0.2, 0.0, 0.0], vec![0.0, 0.0, -0.2]]);
    assert_eq!(res.series("u")?, &[3.0; 3]); // inputs are stored too, last in the resolution order
    assert_eq!(
        (res.columns("s"), res.columns("v"), res.columns("m")),
        (Some(1), Some(2), None)
    );
    assert_eq!(res.row_columns("m"), Some((2, 3)));
    assert_eq!(res.stores(), &["m", "v", "s", "x", "u"]);
    assert_eq!(res.store_names().collect::<Vec<_>>(), ["s", "x", "u", "v"]);
    assert_eq!(res.store_matrix_names().collect::<Vec<_>>(), ["m"]);
    assert_eq!(res.all_names().collect::<Vec<_>>(), ["time", "s", "x", "u", "v", "m"]);
    let err = res.series("v").err().map(|e| e.to_string());
    assert_eq!(err.as_deref(), Some("Unknown variable: No stored v in system"));
    let err = sim.model_mut().store(r, "nope").err().map(|e| e.to_string());
    assert_eq!(
        err.as_deref(),
        Some("Unknown variable: Could not find variable 'nope' to store")
    );
    Ok(())
}

#[test]
fn a_changed_kind_or_shape_reads_as_nan_of_the_stored_shape() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let b = m.insert_leaf(LeafSystem::new(|_| BareSystem));
    m.leaf_mut(b)?.input("u", 1.0, "");
    m.leaf_mut(b)?.output_vector("v", 2, &[1.0, 2.0], "");
    m.store(b, "u")?;
    m.store(b, "v")?;
    m.add_root(b, None)?;
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    let d = sim.model_mut().leaf_mut(b)?;
    d.inputs.register_vector("u", 2, &[], ""); // Swift: `try?` on getScalar gives NaN
    d.outputs.register_vector("v", 3, &[5.0; 3], ""); // Swift appends 3 values; NaN of length 2 here
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    let res = sim.model().results(b)?;
    assert_eq!(res.series("u")?.len(), 3);
    assert!(res.series("u")?[2].is_nan());
    assert_eq!(&res.vector_series("v")?[..4], &[1.0, 2.0, 1.0, 2.0]);
    assert!(res.vector_series("v")?[4..].iter().all(|v| v.is_nan()));
    assert_eq!(res.vector_series("v")?.len(), 6);
    Ok(())
}

#[test]
fn store_all_follows_swift_set_order_and_recurses() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.store_all(msd)?;
    let stores = m.results(msd)?.stores().to_vec();
    let mut want: Vec<String> = Vec::new();
    for k in [SetKind::Inputs, SetKind::States, SetKind::Ders, SetKind::Outputs] {
        want.extend(m.set(msd, k)?.all_names().map(str::to_string));
    }
    assert_eq!(stores, want);

    let comp = m.insert_composite();
    let inner = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.add_subsystem(comp, inner, "msd")?;
    m.expand_single_input(comp, "force", inner, "f", PortValue::Scalar(0.0))?;
    m.expand_single_output(comp, "pos", inner, "x1", PortValue::Scalar(0.0))?;
    m.store_all_recursively(comp)?;
    assert_eq!(m.results(comp)?.stores(), &["force", "pos"]);
    assert_eq!(m.results(inner)?.stores(), want.as_slice());
    m.set_store_interval(comp, -1.0)?; // clamped to 0, on every level
    assert_eq!((m.results(comp)?.interval(), m.results(inner)?.interval()), (0.0, 0.0));
    m.set_store_interval(comp, 0.25)?;
    assert_eq!(m.results(inner)?.interval(), 0.25);
    m.add_root(comp, None)?;
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    // Due at t >= next; off the schedule, next = t + interval: samples at 0, 0.3, 0.6, 0.9.
    let times = sim.model().results(inner)?.times();
    assert_eq!(times.len(), 4, "{times:?}");
    assert!(
        times
            .iter()
            .zip([0.0, 0.3, 0.6, 0.9])
            .all(|(a, b)| (a - b).abs() < 1e-12)
    );
    Ok(())
}

#[test]
fn the_boundary_sample_of_a_continued_run_is_stored_once() -> Result<(), DynError> {
    // The sample at a run boundary is observed twice; the store keeps one.
    let (mut sim, r) = ramp_sim()?;
    sim.model_mut().store(r, "s")?;
    sim.simulate(0.3, 0.1, Solver::rk4())?;
    sim.simulate(0.3, 0.1, Solver::rk4())?;
    let res = sim.model().results(r)?;
    assert_eq!(res.len(), 7);
    assert!(res.times().windows(2).all(|w| w[1] > w[0] + 1e-12));
    Ok(())
}

#[test]
fn rewinding_keeps_a_late_store_aligned_with_time() -> Result<(), DynError> {
    // Swift truncates each history to the snapshot length from its own start, misaligning a late store.
    let (mut sim, r) = ramp_sim()?;
    sim.model_mut().store(r, "s")?;
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    sim.model_mut().store(r, "v")?;
    sim.simulate(0.5, 0.1, Solver::rk4())?;
    let snap = sim.snapshot()?;
    let before: Vec<f64> = sim.model().results(r)?.vector_series("v")?.to_vec();
    sim.simulate(0.5, 0.1, Solver::rk4())?;
    sim.restore(&snap)?;
    let res = sim.model().results(r)?;
    assert_eq!(res.len(), 16);
    let after = res.vector_series("v")?;
    assert_eq!(after.len(), before.len());
    assert!(after.iter().zip(&before).all(|(a, b)| a.to_bits() == b.to_bits()));
    let t15 = res.times()[15];
    assert_eq!(&after[30..], &[t15, 2.0 * t15]);
    Ok(())
}

#[test]
fn reserved_capacity_holds_a_whole_run() -> Result<(), DynError> {
    let (mut sim, r) = ramp_sim()?;
    sim.model_mut().store(r, "m")?;
    sim.model_mut().results_mut(r)?.reserve(1001);
    let cap = sim.model().results(r)?.capacity();
    sim.simulate(100.0, 0.1, Solver::rk4())?;
    assert_eq!(sim.model().results(r)?.len(), 1001);
    assert_eq!(sim.model().results(r)?.capacity(), cap);
    Ok(())
}
