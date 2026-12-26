// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift tests of the store handler and results, ported with Swift's expected
//! values: #4 `regressionBug05And06StoreHandlerMatrixAlignment`, #6 `regressionBug08To14CompositeSystemFixes`,
//! #22 `storeHandlerFullSuite`.

mod common;

use common::systems::{InOutTestSystem, ParameterTestSystem};
use sarita_sim_dynamics::library::{VanDerPol, py_van_der_pol};
use sarita_sim_dynamics::{DynError, LeafSystem, Model, PortValue, SetKind, Simulation, Solver, SystemId};

#[test]
fn regression_bug05_and_06_store_handler_matrix_alignment() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let sys = sim.model_mut().insert_leaf(LeafSystem::new(InOutTestSystem::build));
    // interval and next store time start at 0.
    let store = sim.model().results(sys)?;
    assert_eq!((store.interval(), store.next_time()), (0.0, 0.0));

    // a matrix stored mid-run is padded with whole NaN matrices.
    let ref_mat = [vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0]];
    let m = sim.model_mut();
    m.leaf_mut(sys)?.inputs.set_matrix_rows("input_matrix", &ref_mat)?;
    m.add_root(sys, None)?;
    sim.simulate(2.0, 1.0, Solver::rk4())?; // t = 0, 1, 2
    sim.model_mut().store(sys, "input_output_matrix")?;
    sim.simulate(2.0, 1.0, Solver::rk4())?; // t = 3, 4

    let matrices = sim.model().results(sys)?.matrices("input_output_matrix")?;
    assert_eq!(matrices.len(), 5);
    for step in &matrices[..3] {
        assert!(step.iter().all(|row| row.iter().all(|v| v.is_nan())));
    }
    for step in &matrices[3..] {
        assert_eq!(step, &ref_mat);
    }
    Ok(())
}

#[test]
fn regression_bug08_to_14_composite_system_fixes() -> Result<(), DynError> {
    let mut m = Model::new();
    let comp = m.insert_composite();
    let sub = m.insert_leaf(LeafSystem::new(InOutTestSystem::build));
    let param_sys = m.insert_leaf(LeafSystem::new(ParameterTestSystem::build));
    m.leaf_mut(param_sys)?
        .pars
        .set_vector("parameter_vector", &[7.0, 8.0])?;
    m.add_subsystem(comp, sub, "sub")?;
    m.add_subsystem(comp, param_sys, "paramSys")?;

    // empty matrix ports.
    m.add_port_in_matrix(comp, "empty_mat_in", &[], "")?;
    m.add_port_out_matrix(comp, "empty_mat_out", &[], "")?;

    // addPortOutScalar keeps its initial value.
    m.add_port_out(comp, "custom_out", 42.5, "non-zero init")?;
    assert_eq!(m.set(comp, SetKind::Outputs)?.get_scalar("custom_out")?, 42.5);

    // connectPortIn keeps a non-zero port value and writes it to the child.
    m.add_port_in(comp, "custom_in", 9.75, "non-zero in")?;
    m.connect_port_in(comp, "custom_in", sub, "input_scalar")?;
    assert_eq!(m.set(comp, SetKind::Inputs)?.get_scalar("custom_in")?, 9.75);
    assert_eq!(m.leaf(sub)?.inputs.get_scalar("input_scalar")?, 9.75);

    // storeRecursively across the hierarchy.
    m.store_recursively(comp, "input_scalar")?;
    assert!(m.results(sub)?.stores().iter().any(|n| n == "input_scalar"));

    // the composite parameter proxy returns the forwarded value.
    m.add_par(comp, param_sys, "parameter_vector")?;
    let forwarded = m.pars(comp, "parameter_vector")?.get_vector("parameter_vector")?;
    assert_eq!(forwarded, &[7.0, 8.0]);
    Ok(())
}

#[derive(Clone, Copy, Debug)]
#[allow(clippy::enum_variant_names)] // Swift's class names
enum Make {
    VanDerPol,
    PyVanDerPol,
    CompositeVanDerPol,
}

/// Swift's three factories.
fn make(m: &mut Model, kind: Make) -> Result<SystemId, DynError> {
    Ok(match kind {
        Make::VanDerPol => m.insert_leaf(LeafSystem::new(VanDerPol::build)),
        Make::PyVanDerPol => m.insert_leaf(LeafSystem::new(py_van_der_pol)),
        Make::CompositeVanDerPol => {
            let c = m.insert_composite();
            let vdp = m.insert_leaf(LeafSystem::new(VanDerPol::build));
            m.add_subsystem(c, vdp, "vdp")?;
            m.expand_single_output(c, "x", vdp, "x", PortValue::Scalar(0.0))?;
            m.expand_single_output(c, "dx", vdp, "dx", PortValue::Scalar(0.0))?;
            m.expand_single_input(c, "a", vdp, "a", PortValue::Scalar(0.0))?;
            c
        }
    })
}

#[test]
fn store_handler_full_suite() -> Result<(), DynError> {
    for kind in [Make::VanDerPol, Make::PyVanDerPol, Make::CompositeVanDerPol] {
        let mut sim = Simulation::new();
        let sys = make(sim.model_mut(), kind)?;
        assert!(sim.model_mut().store(sys, "xyxyxy").is_err(), "{kind:?}");
        let m = sim.model_mut();
        m.store(sys, "x")?;
        m.store(sys, "dx")?;
        m.store(sys, "a")?;
        m.add_root(sys, None)?;
        sim.simulate(10.0, 0.1, Solver::rk4())?;
        let res = sim.model().results(sys)?;
        assert_eq!(res.series("x")?.len(), 101, "{kind:?}");
        assert_eq!(res.series("dx")?.len(), 101);
        assert_eq!(res.series("a")?.len(), 101);
        assert!(res.series("a")?.iter().all(|&v| v == 1.0), "{kind:?}");

        // Continue without a duplicate sample at t = 1.0.
        let mut cont_sim = Simulation::new();
        let cont_sys = make(cont_sim.model_mut(), kind)?;
        cont_sim.model_mut().add_root(cont_sys, None)?;
        cont_sim.model_mut().store(cont_sys, "x")?;
        cont_sim.simulate(1.0, 0.1, Solver::rk4())?;
        cont_sim.simulate(1.0, 0.1, Solver::rk4())?;
        assert_eq!(cont_sim.model().results(cont_sys)?.times().len(), 21);

        // Store interval 0.2 s over 2.0 s: 11 samples.
        let mut int_sim = Simulation::new();
        let int_sys = make(int_sim.model_mut(), kind)?;
        int_sim.model_mut().set_store_interval(int_sys, 0.2)?;
        int_sim.model_mut().add_root(int_sys, None)?;
        int_sim.simulate(2.0, 0.1, Solver::rk4())?;
        assert_eq!(int_sim.model().results(int_sys)?.times().len(), 11, "{kind:?}");

        // Stored mid-run: 6 NaN samples, then 5 samples of 1.0.
        let mut mid_sim = Simulation::new();
        let mid_sys = make(mid_sim.model_mut(), kind)?;
        mid_sim.model_mut().add_root(mid_sys, None)?;
        mid_sim.simulate(5.0, 1.0, Solver::rk4())?;
        mid_sim.model_mut().store(mid_sys, "a")?;
        mid_sim.simulate(5.0, 1.0, Solver::rk4())?;
        let a_res = mid_sim.model().results(mid_sys)?.series("a")?;
        assert_eq!(a_res.len(), 11);
        assert!(a_res[..6].iter().all(|v| v.is_nan()));
        assert!(a_res[6..].iter().all(|&v| v == 1.0));
    }
    Ok(())
}
