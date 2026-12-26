// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift tests ported with Swift's expected values, with the
//! `RigidBody` and `ReadTextInput` blocks:
//! - #24 `InputOutputAndParameterTests.invalidVariableAccessAndMutations`;
//! - #26 `InputOutputAndParameterTests.variableDescriptionFormatting`;
//! - #25 `inputAndOutputInitAndChange`;
//! - #30 `inheritanceReadTextInputAndUnifiedShapeAPIs` (the table file goes to the system temp folder);
//! - #7 `ConfigAndUpstreamBugFixTests.regressionBug15To21SystemAndEngineFixes`.
//!
//! `#expect(throws: SimError.self)` becomes `assert!(r.is_err())`, here also naming the variant Swift throws.

mod common;

use common::systems::{InOutTestSystem, PostStepTestSystemCpp, PythonInOutTestSystem};
use sarita_sim_dynamics::library::{
    Adder, Adder3D, PredatorPrey, ReadTextInput, RigidBody, VanDerPol, python_adder, python_adder3d,
};
use sarita_sim_dynamics::{BareSystem, DynError, LeafSystem, Simulation, Solver, VariableSet};

#[test]
fn invalid_variable_access_and_mutations() {
    for mut sys in [LeafSystem::new(Adder3D::build), LeafSystem::new(python_adder3d)] {
        let d = sys.data_mut();
        assert!(matches!(
            d.inputs.get_scalar("xyxyxy"),
            Err(DynError::UnknownVariable(_))
        ));
        assert!(matches!(
            d.outputs.get_scalar("xyxyxy"),
            Err(DynError::UnknownVariable(_))
        ));
        assert!(matches!(
            d.inputs.set_vector("input1", &[0.0, 0.0]),
            Err(DynError::DimensionMismatch(_))
        ));
        assert!(matches!(
            d.inputs.set_scalar("input1", 1.0),
            Err(DynError::TypeMismatch(_))
        ));
    }
    for mut sys in [LeafSystem::new(Adder::build), LeafSystem::new(python_adder)] {
        let r = sys.data_mut().inputs.set_vector("input1", &[0.0, 0.0]);
        assert_eq!(
            r,
            Err(DynError::TypeMismatch("Variable 'input1' is a scalar".to_string()))
        );
    }
}

#[test]
fn variable_description_formatting() -> Result<(), DynError> {
    let sys = LeafSystem::new(VanDerPol::build);
    let d = sys.data();
    let input_repr = d.inputs.to_string();
    assert!(
        input_repr.contains("         b       1.0  Scaling coefficient"),
        "{input_repr}"
    );
    assert_eq!(d.inputs.description("b")?, "Scaling coefficient");

    let state_repr = d.states.to_string();
    assert!(
        state_repr.contains("         x       1.0  Position coordinate"),
        "{state_repr}"
    );
    assert_eq!(d.states.description("x")?, "Position coordinate");

    // the derivative description is keyed by the derivative name.
    let der_repr = d.ders.to_string();
    assert!(der_repr.contains("dx"));
    assert_eq!(d.ders.description("dx")?, "Position coordinate");
    Ok(())
}

#[test]
fn input_and_output_init_and_change() -> Result<(), DynError> {
    for build in [LeafSystem::new(Adder3D::build), LeafSystem::new(python_adder3d)] {
        let mut sim = Simulation::new();
        let sys = sim.model_mut().insert_leaf(build);
        let d = sim.model_mut().leaf_mut(sys)?;
        assert_eq!(d.inputs.get_vector("input1")?, &[0.0, 0.0, 0.0]);
        assert_eq!(d.outputs.get_vector("output1")?, &[0.0, 0.0, 0.0]);
        d.inputs.set_vector("input1", &[1.0, 2.0, 3.0])?;
        assert_eq!(d.inputs.get_vector("input1")?, &[1.0, 2.0, 3.0]);

        sim.model_mut().add_root(sys, None)?;
        sim.simulate(1.0, 0.1, Solver::rk4())?;
        assert_eq!(sim.model().leaf(sys)?.outputs.get_vector("output1")?, &[1.0, 2.0, 3.0]);
    }

    let ref_mat = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]];
    let zero_mat = vec![vec![0.0; 3]; 3];
    for mut sys in [
        LeafSystem::new(InOutTestSystem::build),
        LeafSystem::try_new(PythonInOutTestSystem::build)?,
    ] {
        let d = sys.data_mut();
        assert_eq!(d.outputs.matrix_rows("input_output_matrix")?, zero_mat);
        d.inputs.set_matrix_rows("input_matrix", &ref_mat)?;
        assert_eq!(d.inputs.matrix_rows("input_matrix")?, ref_mat.map(Vec::from).to_vec());
    }

    for mut sys in [LeafSystem::new(Adder::build), LeafSystem::new(python_adder)] {
        let d = sys.data_mut();
        assert_eq!(d.outputs.get_scalar("output1")?, 0.0);
        d.inputs.set_scalar("input1", 1.234)?;
        assert_eq!(d.inputs.get_scalar("input1")?, 1.234);
    }

    let mut read_sys = LeafSystem::new(ReadTextInput::build);
    read_sys.data_mut().pars.set_string("filename", "hej.txt")?;
    assert_eq!(read_sys.data().pars.get_string("filename")?, "hej.txt");
    Ok(())
}

#[test]
fn inheritance_read_text_input_and_unified_shape_apis() -> Result<(), DynError> {
    // `InheritanceTester` adds nothing to `InOutTestSystem`.
    let inherited = LeafSystem::new(InOutTestSystem::build);
    assert_eq!(inherited.data().states.get_scalar("state_scalar")?, 1.23);

    // Unified shape-based registration and 0×C matrix preservation.
    let mut custom = LeafSystem::new(BareSystem::build);
    let d = custom.data_mut();
    d.add_state("s_vec", "ds_vec", 2, 1, "No Description");
    d.add_input("in_mat", 0, 3, "No Description");
    d.add_output("out_mat", 2, 2, "No description");
    assert_eq!(d.states.get_vector("s_vec")?, &[0.0, 0.0]);
    d.inputs.set_matrix_rows::<Vec<f64>>("in_mat", &[])?;
    assert!(matches!(
        d.inputs.set_matrix_rows("in_mat", &[[1.0, 2.0, 3.0]]),
        Err(DynError::DimensionMismatch(_))
    ));
    assert_eq!(custom.type_name(), "SimSystem");

    // A 1000-row table `t, t²` written as `%.6e %.6e`, played out by a simulation.
    let path = std::env::temp_dir().join(format!("pysim_readtext_{}_{:p}.txt", std::process::id(), &custom));
    let mut lines = Vec::new();
    let mut value_array = Vec::new();
    for idx in 0..1000 {
        let t = idx as f64 * 0.1;
        let v = t * t;
        value_array.push(v);
        lines.push(format!("{t:.6e} {v:.6e}"));
    }
    std::fs::write(&path, lines.join("\n")).map_err(|e| DynError::FileReadFailed(e.to_string()))?;
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let read_sys = m.insert_leaf(LeafSystem::new(ReadTextInput::build));
    m.store(read_sys, "column_1")?;
    m.leaf_mut(read_sys)?
        .pars
        .set_string("filename", &path.to_string_lossy())?;
    m.add_root(read_sys, Some("InputSystem"))?;
    let run = sim.simulate(100.0, 0.1, Solver::rk4());
    let _ = std::fs::remove_file(&path);
    run?;
    let out = sim.model().results(read_sys)?.series("column_1")?;
    assert!(
        (out[3] - value_array[3]).abs() < 1e-12,
        "{} vs {}",
        out[3],
        value_array[3]
    );
    assert_eq!(sim.model().behaviour::<ReadTextInput>(read_sys)?.table().len(), 1000);
    Ok(())
}

#[test]
fn regression_bug15_to_21_system_and_engine_fixes() -> Result<(), DynError> {
    let mut vars = VariableSet::new();
    vars.register_vector("empty_vec", 0, &[], "Empty");
    vars.register_matrix("norm_mat", 2, 2, &[vec![5.0]], "Normalized");
    assert!(vars.to_string().contains("empty_vec"));
    assert_eq!(vars.matrix_rows("norm_mat")?, vec![vec![5.0, 0.0], vec![0.0, 0.0]]);

    // PredatorPrey states start at 1 and 2.
    let pp = LeafSystem::new(PredatorPrey::build);
    assert_eq!(pp.data().states.get_scalar("x")?, 1.0);
    assert_eq!(pp.data().states.get_scalar("y")?, 2.0);

    // The exact ZYX Euler matrix is orthogonal.
    let r = RigidBody::rotmat_to_global(0.4, -0.3, 0.7, true);
    for i in 0..3 {
        for j in 0..3 {
            let dot = r[i][0] * r[j][0] + r[i][1] * r[j][1] + r[i][2] * r[j][2];
            let expected = if i == j { 1.0 } else { 0.0 };
            assert!((dot - expected).abs() < 1e-14, "R R^T [{i}][{j}] = {dot}");
        }
    }

    // A missing file, then a time before the first row, read the first row.
    let mut rti = LeafSystem::new(ReadTextInput::build);
    rti.data_mut()
        .pars
        .set_string("filename", "/nonexistent/path/does_not_exist.txt")?;
    rti.pre_sim()?;
    rti.do_step(0.0)?;
    let table = rti
        .behaviour_mut::<ReadTextInput>()
        .ok_or(DynError::TypeMismatch("ReadTextInput".into()))?;
    table.load_from_text("5.0 12.5\n10.0 25.0");
    rti.do_step(0.0)?;
    assert_eq!(rti.data().outputs.get_scalar("column_1")?, 12.5);

    // With post-step sync, three observations (0, 0.1, 0.2) double the state three times.
    let mut sim = Simulation::new();
    let ps = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(PostStepTestSystemCpp::build));
    sim.sync_post_step = true;
    sim.model_mut().add_root(ps, None)?;
    sim.simulate(0.2, 0.1, Solver::rk4())?;
    let s = sim.model().leaf(ps)?.states.get_scalar("state_scalar")?;
    assert!((s - 1.23 * 8.0).abs() < 1e-12, "state_scalar {s}");
    // The vector and matrix states took part in the sync too (packed after the scalar, in binding order).
    assert_eq!(
        sim.model().leaf(ps)?.states.get_vector("state_vector")?,
        &[4.56 * 8.0; 3]
    );
    Ok(())
}
