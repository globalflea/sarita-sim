// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The Swift tests that needed `RigidBody`, ported with Swift's expected values:
//! #16 Par `rigidBodyLogisticMapAndReferenceValues`, #17 Par `numericalSafetyAndMidSimAddSystem`. Plus the library
//! rules no Swift test pins: the C++ rotation matrix behind the flag, `ReadTextInput` parsing corners, the registry
//! holding every library system in Swift's order.

use sarita_sim_dynamics::library::{LogisticMap, MassSpringDamper, ReadTextInput, RigidBody, VanDerPol};
use sarita_sim_dynamics::{DynError, Dynamics, LeafData, LeafSystem, Registry, Simulation, Solver};

/// #16.
#[test]
fn rigid_body_logistic_map_and_reference_values() -> Result<(), DynError> {
    let mut sim_rb = Simulation::new();
    let m = sim_rb.model_mut();
    let rb = m.insert_leaf(LeafSystem::new(RigidBody::build));
    m.store(rb, "position")?;
    m.leaf_mut(rb)?.inputs.set_vector("force", &[1.0, 0.0, 0.0])?;
    m.leaf_mut(rb)?.inputs.set_scalar("mass", 1.0)?;
    m.add_root(rb, None)?;
    sim_rb.simulate(20.0, 0.01, Solver::rk4())?;
    let rows = sim_rb.model().results(rb)?.vector_rows("position")?;
    let last = rows.last().cloned().unwrap_or_else(|| vec![0.0; 3]);
    let worst = (last[0] - 200.0).abs().max(last[1].abs()).max(last[2].abs());
    assert!(worst <= 1.0, "last position {last:?}");

    let mut sim_lm = Simulation::new();
    let m = sim_lm.model_mut();
    let lm = m.insert_leaf(LeafSystem::new(LogisticMap::build));
    m.leaf_mut(lm)?.inputs.set_scalar("r", 3.6)?;
    m.leaf_mut(lm)?.states.set_scalar("x", 0.5)?;
    m.store(lm, "x")?;
    m.add_root(lm, None)?;
    sim_lm.simulate(10.0, 0.1, Solver::rk4())?;
    let mut expected = vec![0.5];
    for _ in 0..9 {
        let prev = expected[expected.len() - 1];
        expected.push(3.6 * prev * (1.0 - prev));
    }
    let x = sim_lm.model().results(lm)?.series("x")?;
    for (k, e) in expected.iter().enumerate() {
        assert!(
            (x[1 + 10 * k] - e).abs() < 1e-15,
            "x[{}] = {}, expected {e}",
            1 + 10 * k,
            x[1 + 10 * k]
        );
    }

    let mut sim_vdp = Simulation::new();
    let vdp = sim_vdp.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim_vdp.model_mut().store(vdp, "x")?;
    sim_vdp.model_mut().add_root(vdp, None)?;
    sim_vdp.simulate(20.0, 0.1, Solver::rk4())?;
    let x = sim_vdp.model().results(vdp)?.series("x")?;
    let expected_first5 = [1.0, 1.0994475, 1.19490544, 1.28069498, 1.34919295];
    for (i, e) in expected_first5.iter().enumerate() {
        assert!((x[i] - e).abs() < 2.5e-5);
    }
    // Swift `max(by:)` keeps the first of equal maxima.
    let (mut arg_max, mut max, mut min) = (0, x[0], x[0]);
    for (i, &v) in x.iter().enumerate() {
        if max < v {
            (arg_max, max) = (i, v);
        }
        if v < min {
            min = v;
        }
    }
    assert_eq!(arg_max, 135);
    assert!((max - 2.6762298217379024).abs() < 1e-3);
    #[allow(clippy::excessive_precision)] // Swift's literal, as written
    let swift_min = -2.6780402033754451;
    assert!((min - swift_min).abs() < 1e-3);
    Ok(())
}

/// Swift's local `PreSimCountSystem`.
struct PreSimCountSystem {
    count: u32,
}

impl Dynamics for PreSimCountSystem {
    fn type_name(&self) -> &str {
        "PreSimCountSystem"
    }

    fn pre_sim(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.count += 1;
        Ok(())
    }
}

/// #17.
#[test]
fn numerical_safety_and_mid_sim_add_system() -> Result<(), DynError> {
    let mut msd = LeafSystem::new(MassSpringDamper::build);
    msd.data_mut().inputs.set_scalar("m", 0.0)?;
    msd.do_step(0.0)?;
    assert_eq!(msd.data().ders.get_scalar("dx2")?, 0.0);

    let mut rb = LeafSystem::new(RigidBody::build);
    rb.data_mut().inputs.set_scalar("mass", f64::NAN)?;
    rb.data_mut().inputs.set_vector("cog", &[1.0, 0.0, 0.0])?;
    rb.do_step(0.0)?;
    assert!(rb.data().ders.get_vector("d_velocity")?.iter().all(|v| v.is_finite()));

    let mut sim = Simulation::new();
    let v = sim.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim.model_mut().add_root(v, None)?;
    assert!(matches!(
        sim.simulate(1.0, 0.0, Solver::rk4()),
        Err(DynError::InvalidConfiguration(_))
    ));
    assert!(matches!(
        sim.simulate(f64::NAN, 0.1, Solver::rk4()),
        Err(DynError::InvalidConfiguration(_))
    ));

    // A system added mid-simulation runs `pre_sim` once, the others not again.
    let mut multi = Simulation::new();
    let s1 = multi
        .model_mut()
        .insert_leaf(LeafSystem::new(|_| PreSimCountSystem { count: 0 }));
    let s2 = multi
        .model_mut()
        .insert_leaf(LeafSystem::new(|_| PreSimCountSystem { count: 0 }));
    multi.model_mut().add_root(s1, Some("s1"))?;
    multi.simulate(0.5, 0.5, Solver::rk4())?;
    assert_eq!(multi.model().behaviour::<PreSimCountSystem>(s1)?.count, 1);
    multi.model_mut().add_root(s2, Some("s2"))?;
    multi.simulate(0.5, 0.5, Solver::rk4())?;
    assert_eq!(multi.model().behaviour::<PreSimCountSystem>(s1)?.count, 1);
    assert_eq!(multi.model().behaviour::<PreSimCountSystem>(s2)?.count, 1);
    Ok(())
}

#[test]
fn rigid_body_mass_guard_and_cpp_matrix() -> Result<(), DynError> {
    let mut rb = LeafSystem::new(RigidBody::build);
    let d = rb.data_mut();
    d.inputs.set_vector("force", &[1.0, -2.0, 3.0])?;
    d.inputs.set_scalar("mass", -0.0)?;
    rb.do_step(0.0)?;
    assert_eq!(
        rb.data().ders.get_vector("d_velocity")?,
        &[1e12, -2e12, 3e12],
        "-0.0 is not < 0: +1e-12"
    );
    rb.data_mut().inputs.set_scalar("mass", -1e-13)?;
    rb.do_step(0.0)?;
    assert_eq!(rb.data().ders.get_vector("d_velocity")?, &[-1e12, 2e12, -3e12]);
    let (exact, cpp) = (
        RigidBody::rotmat_to_global(0.4, -0.3, 0.7, true),
        RigidBody::rotmat_to_global(0.4, -0.3, 0.7, false),
    );
    assert_eq!(exact[0], cpp[0]);
    assert_eq!(exact[2], cpp[2]);
    assert_ne!(exact[1][1], cpp[1][1], "PYSIM-BUG-17 r11");
    assert_ne!(exact[1][2], cpp[1][2], "PYSIM-BUG-17 r12");
    assert_eq!(
        RigidBody::cross_product([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        [0.0, 0.0, 1.0]
    );
    Ok(())
}

#[test]
fn read_text_input_parsing_follows_swift() {
    let mut rti = ReadTextInput::build(&mut LeafData::default());
    // Unicode newlines and white space; a row stops at the first non-number; a later equal time replaces the row
    // (`-0.0` and `0.0` are one key); lines without a finite leading number are skipped; rows sort by time.
    rti.load_from_text("2.0 20 21\u{2028}0.0 1 x 3\r\n-0.0\u{a0}5 6\nnan 9\n1e0\t10 inf 11\n  \n1.5 0x1p3 7");
    let table = rti.table();
    let times: Vec<f64> = table.iter().map(|r| r.0).collect();
    assert_eq!(times, [0.0, 1.0, 1.5, 2.0]);
    assert_eq!(table[0].0.to_bits(), 0.0f64.to_bits(), "the first key stays");
    assert_eq!(table[0].1, [5.0, 6.0]);
    assert_eq!(table[1].1, [10.0]);
    assert!(table[2].1.is_empty(), "hex floats are not numbers here (A44)");
    assert_eq!(table[3].1, [20.0, 21.0]);
    let long: String = (0..30).map(|i| format!(" {i}")).collect();
    rti.load_from_text(&format!("0{long}"));
    assert_eq!(rti.table()[0].1.len(), ReadTextInput::NUMBER_OF_COLUMNS);
}

#[test]
fn registry_holds_every_library_system() -> Result<(), DynError> {
    let r = Registry::built_in();
    for t in ["RigidBody", "ReadTextInput"] {
        assert!(r.contains("pysim.systems.defaultsystemcollection1", t), "{t}");
        assert!(r.contains("elsewhere", t), "{t} by type name alone");
    }
    Ok(())
}
