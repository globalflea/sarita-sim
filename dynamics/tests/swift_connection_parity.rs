// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift tests of connections (vector and matrix connections, element connections, composite ports of every
//! kind, parameter forwarding), ported with Swift's expected values: #3
//! `regressionBug02To04And11Connections`, #20 `compositePortConnections`, #27 `connectedVectorAndMatrixSystems`,
//! #28 `vectorElementConnectionsNaNGuardsAndDerOutputs`, #29 `parameterTestSuite`.

mod common;

use std::collections::BTreeMap;

use common::systems::{InOutTestSystem, ParameterTestSystem, PythonInOutTestSystem};
use sarita_sim_dynamics::library::{Adder3D, MassSpringDamper, python_adder3d};
use sarita_sim_dynamics::{DynError, LeafSystem, Model, SetKind, Simulation, Solver, SystemId};

fn in_out(m: &mut Model, python: bool) -> Result<SystemId, DynError> {
    Ok(if python {
        m.insert_leaf(LeafSystem::try_new(PythonInOutTestSystem::build)?)
    } else {
        m.insert_leaf(LeafSystem::new(InOutTestSystem::build))
    })
}

fn adder3d(m: &mut Model, python: bool) -> SystemId {
    if python {
        m.insert_leaf(LeafSystem::new(python_adder3d))
    } else {
        m.insert_leaf(LeafSystem::new(Adder3D::build))
    }
}

#[test]
fn regression_bug02_to_04_and_11_connections() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let s1 = in_out(m, false)?;
    let s2 = in_out(m, false)?;
    m.leaf_mut(s1)?.inputs.set_vector("input_vector", &[42.0, 99.0, 7.0])?;
    m.connect_element(s1, "input_output_vector", s2, "input_scalar", 0)?;
    m.add_root(s1, None)?;
    m.add_root(s2, None)?;
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    assert_eq!(sim.model().leaf(s2)?.outputs.get_scalar("input_output_scalar")?, 42.0);
    assert_eq!(sim.model().connections(s1)?.first().and_then(|c| c.element), Some(0));

    // out-of-bounds element indices.
    let m = sim.model_mut();
    let r = m.connect_element(s1, "input_output_vector", s2, "input_scalar", 3);
    assert!(matches!(r, Err(DynError::IndexOutOfBounds { index: 3, count: 3, .. })));
    let r = m.connect_element(s1, "input_output_vector", s2, "input_scalar", -1);
    assert!(matches!(
        r,
        Err(DynError::IndexOutOfBounds {
            index: -1,
            count: 3,
            ..
        })
    ));

    // NaN inside a connected vector.
    let mut nan_vec_sim = Simulation::new();
    let m = nan_vec_sim.model_mut();
    let v1 = adder3d(m, false);
    let v2 = adder3d(m, false);
    m.leaf_mut(v1)?.inputs.set_vector("input1", &[1.0, f64::NAN, 3.0])?;
    m.connect(v1, "output1", v2, "input1")?;
    m.add_root(v1, None)?;
    m.add_root(v2, None)?;
    let r = nan_vec_sim.simulate(0.1, 0.1, Solver::rk4());
    assert!(matches!(r, Err(DynError::NanOutput(ref n)) if n == "output1"));
    Ok(())
}

#[test]
fn composite_port_connections() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let cs = m.insert_composite();
    let sub = in_out(m, false)?;
    m.add_subsystem(cs, sub, "subsystem_0")?;
    m.add_port_in(cs, "scalar_in_0", -1.0, "")?;
    m.connect_port_in(cs, "scalar_in_0", sub, "input_scalar")?;
    m.add_port_out(cs, "output_scalar_0", -1.0, "")?;
    m.connect_port_out(cs, "output_scalar_0", sub, "input_output_scalar")?;

    m.add_port_in_vector(cs, "vector_in_0", &[1.0, 2.0, 3.0], "")?;
    m.connect_port_in(cs, "vector_in_0", sub, "input_vector")?;
    m.add_port_out_vector(cs, "output_vector_0", &[-1.0, -1.0, -1.0], "")?;
    m.connect_port_out(cs, "output_vector_0", sub, "input_output_vector")?;
    m.add_port_out(cs, "output_vec_elem_1", 0.0, "")?;
    m.connect_port_out_element(cs, "output_vec_elem_1", sub, "input_output_vector", 1)?;

    m.add_port_in_matrix(cs, "matrix_in_0", &[vec![1.0, 2.0], vec![3.0, 4.0]], "")?;
    m.connect_port_in(cs, "matrix_in_0", sub, "input_matrix")?;
    m.add_port_out_matrix(cs, "output_matrix_0", &[vec![-1.0, -1.0], vec![-1.0, -1.0]], "")?;
    m.connect_port_out(cs, "output_matrix_0", sub, "input_output_matrix")?;

    let ref_scalar = 5.0;
    let ref_vec = [6.0, 7.0, 8.0];
    let ref_mat = [vec![9.0, 10.0, 11.0], vec![12.0, 13.0, 14.0], vec![15.0, 16.0, 17.0]];
    let inputs = m.set_mut(cs, SetKind::Inputs)?;
    inputs.set_scalar("scalar_in_0", ref_scalar)?;
    inputs.set_vector("vector_in_0", &ref_vec)?;
    inputs.set_matrix_rows("matrix_in_0", &ref_mat)?;

    m.add_root(cs, None)?;
    sim.simulate(0.5, 0.1, Solver::rk4())?;
    let out = sim.model().set(cs, SetKind::Outputs)?;
    assert_eq!(out.get_scalar("output_scalar_0")?, ref_scalar);
    assert_eq!(out.get_vector("output_vector_0")?, &ref_vec);
    assert_eq!(out.get_scalar("output_vec_elem_1")?, 7.0);
    assert_eq!(out.matrix_rows("output_matrix_0")?, ref_mat);
    Ok(())
}

#[test]
fn connected_vector_and_matrix_systems() -> Result<(), DynError> {
    // Adder3D / PythonAdder3D pairs, then InOut pairs.
    for (p1, p2) in [(false, false), (true, true), (false, true), (true, false)] {
        let mut sim = Simulation::new();
        let m = sim.model_mut();
        let (sys1, sys2) = (adder3d(m, p1), adder3d(m, p2));
        m.leaf_mut(sys1)?.inputs.set_vector("input1", &[1.0, 2.0, 3.0])?;
        m.connect(sys1, "output1", sys2, "input1")?;
        m.add_root(sys1, None)?;
        m.add_root(sys2, None)?;
        assert_eq!(sim.model().leaf(sys2)?.outputs.get_vector("output1")?, &[0.0; 3]);
        sim.simulate(1.0, 0.1, Solver::rk4())?;
        assert_eq!(sim.model().leaf(sys2)?.outputs.get_vector("output1")?, &[1.0, 2.0, 3.0]);
    }
    let ref_mat = [vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0]];
    let zero_mat = vec![vec![0.0; 3]; 3];
    for (p1, p2) in [(false, false), (true, true), (false, true), (true, false)] {
        let mut sim = Simulation::new();
        let m = sim.model_mut();
        let (sys1, sys2) = (in_out(m, p1)?, in_out(m, p2)?);
        m.leaf_mut(sys1)?.inputs.set_matrix_rows("input_matrix", &ref_mat)?;
        m.connect(sys1, "input_output_matrix", sys2, "input_matrix")?;
        m.add_root(sys1, None)?;
        m.add_root(sys2, None)?;
        assert_eq!(
            sim.model().leaf(sys2)?.outputs.matrix_rows("input_output_matrix")?,
            zero_mat
        );
        sim.simulate(1.0, 0.1, Solver::rk4())?;
        assert_eq!(
            sim.model().leaf(sys2)?.outputs.matrix_rows("input_output_matrix")?,
            ref_mat
        );
    }
    Ok(())
}

#[test]
fn vector_element_connections_nan_guards_and_der_outputs() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let sys1 = in_out(m, false)?;
    let sys2 = in_out(m, true)?;
    let sys3 = in_out(m, true)?;
    m.leaf_mut(sys1)?.inputs.set_vector("input_vector", &[1.0, 2.0, 3.0])?;
    m.leaf_mut(sys1)?.states.set_vector("state_vector", &[4.0, 5.0, 6.0])?;
    m.connect_element(sys1, "input_output_vector", sys2, "input_scalar", 1)?;
    m.connect_element(sys1, "state_vector", sys3, "input_scalar", 1)?;
    for s in [sys1, sys2, sys3] {
        m.add_root(s, None)?;
    }
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    assert_eq!(sim.model().leaf(sys2)?.outputs.get_scalar("input_output_scalar")?, 2.0);
    assert_eq!(sim.model().leaf(sys3)?.outputs.get_scalar("input_output_scalar")?, 5.0);

    // NaN scalar connection.
    let mut nan_sim1 = Simulation::new();
    let m = nan_sim1.model_mut();
    let (a, b) = (in_out(m, false)?, in_out(m, false)?);
    m.leaf_mut(a)?.inputs.set_scalar("input_scalar", f64::NAN)?;
    m.connect(a, "input_output_scalar", b, "input_scalar")?;
    m.add_root(a, None)?;
    m.add_root(b, None)?;
    assert!(matches!(
        nan_sim1.simulate(0.1, 0.1, Solver::rk4()),
        Err(DynError::NanOutput(_))
    ));

    // NaN matrix connection.
    let mut nan_sim2 = Simulation::new();
    let m = nan_sim2.model_mut();
    let (a, b) = (in_out(m, false)?, in_out(m, false)?);
    let nan_mat = [vec![f64::NAN, 0.0, 0.0], vec![0.0; 3], vec![0.0; 3]];
    m.leaf_mut(a)?.inputs.set_matrix_rows("input_matrix", &nan_mat)?;
    m.connect(a, "input_output_matrix", b, "input_matrix")?;
    m.add_root(a, None)?;
    m.add_root(b, None)?;
    assert!(matches!(
        nan_sim2.simulate(0.1, 0.1, Solver::rk4()),
        Err(DynError::NanOutput(_))
    ));

    // Derivative connected as output (`test_der_as_output`).
    let mut der_sim = Simulation::new();
    let m = der_sim.model_mut();
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    let der_receiver = in_out(m, false)?;
    let out_receiver = in_out(m, false)?;
    m.connect(msd, "dx2", der_receiver, "input_scalar")?;
    m.connect(msd, "acceleration", out_receiver, "input_scalar")?;
    m.store(der_receiver, "input_output_scalar")?;
    m.store(out_receiver, "input_output_scalar")?;
    for s in [msd, der_receiver, out_receiver] {
        m.add_root(s, None)?;
    }
    der_sim.simulate(1.0, 0.1, Solver::rk4())?;
    let from_der = der_sim.model().results(der_receiver)?.series("input_output_scalar")?;
    let from_out = der_sim.model().results(out_receiver)?.series("input_output_scalar")?;
    assert_eq!(from_der.len(), from_out.len());
    for (a, b) in from_der.iter().zip(from_out) {
        assert!((a - b).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn parameter_test_suite() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let sys = m.insert_leaf(LeafSystem::new(ParameterTestSystem::build));
    let map = |pairs: &[(&str, f64)]| {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect::<BTreeMap<_, _>>()
    };
    let vmap = |pairs: &[(&str, &[f64])]| {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_vec()))
            .collect::<BTreeMap<_, _>>()
    };
    let p = &mut m.leaf_mut(sys)?.pars;
    p.set_vector("parameter_vector", &[1.0, 2.0, 3.0])?;
    p.set_matrix("parameter_matrix", &[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]])?;
    p.set_map("parameter_map", map(&[("a", 1.0), ("b", 2.0)]))?;
    p.set_vector_map("parameter_vectormap", vmap(&[("a", &[1.0, 2.0]), ("b", &[3.0, 4.0])]))?;
    let p = &m.leaf(sys)?.pars;
    assert_eq!(p.get_vector("parameter_vector")?, &[1.0, 2.0, 3.0]);
    assert_eq!(
        p.get_matrix("parameter_matrix")?,
        &[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]]
    );
    assert_eq!(p.get_map("parameter_map")?, &map(&[("a", 1.0), ("b", 2.0)]));
    assert_eq!(
        p.get_vector_map("parameter_vectormap")?,
        &vmap(&[("a", &[1.0, 2.0]), ("b", &[3.0, 4.0])])
    );
    assert!(p.to_string().contains("parameter_vector"));

    // Composite parameter forwarding across nested composites.
    let inner = m.insert_composite();
    m.add_subsystem(inner, sys, "param_sys")?;
    m.add_par(inner, sys, "parameter_map")?;
    let outer = m.insert_composite();
    m.add_subsystem(outer, inner, "inner")?;
    m.add_par(outer, inner, "parameter_map")?;
    m.pars_mut(outer, "parameter_map")?
        .set_map("parameter_map", map(&[("a", 9.0), ("b", 10.0)]))?;
    assert_eq!(
        m.leaf(sys)?.pars.get_map("parameter_map")?,
        &map(&[("a", 9.0), ("b", 10.0)])
    );

    m.leaf_mut(sys)?
        .pars
        .set_map("parameter_map", map(&[("a", 1.0), ("b", 2.0)]))?;
    // Swift then adds `sys`, still a child of `inner`, to a fresh simulation. A system has one placement here, so the
    // run places `outer` instead: `sys` runs inside it, and its outputs read only its
    // parameters, so they are the same.
    m.add_root(outer, None)?;
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    let out = &sim.model().leaf(sys)?.outputs;
    assert_eq!(out.get_scalar("output_from_vector")?, 1.0);
    assert_eq!(out.get_scalar("output_from_matrix")?, 1.0);
    assert_eq!(out.get_scalar("output_from_map")?, 1.0);
    assert_eq!(out.get_scalar("output_from_vectormap")?, 2.0);
    Ok(())
}
