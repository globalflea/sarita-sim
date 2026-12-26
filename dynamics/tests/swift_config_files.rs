// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim's own tests, pysim/tests/ (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from Python to Swift, and from Swift to Rust; run by event handlers and scenario documents too.

//! Swift's configuration-file tests (#1 `configFileRoundTripAndMemorySafety`,
//! #18 `customSystemsLoadThroughACopiedRegistry`) translated statement by statement, a file in the layout Apple's
//! `JSONSerialization` writes, and the lenient and strict corners of Swift's reader.

#![cfg(feature = "serde")]

mod common;

use common::systems::InOutTestSystem;
use sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper, SquareWave, VanDerPol};
use sarita_sim_dynamics::system::DEFAULT_MODULE;
use sarita_sim_dynamics::{DynError, LeafSystem, Model, Registry, SetKind, Simulation, Solver, SystemId};
use serde_json::Value;

/// A unique temporary path, removed on drop (Swift's `defer { removeItem }`).
struct TempFile(String);

impl TempFile {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!("{tag}_{}_{n}.json", std::process::id()));
        Self(p.to_string_lossy().into_owned())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Swift `ControlledSpring`.
fn controlled_spring(m: &mut Model) -> Result<SystemId, DynError> {
    let c = m.insert_composite();
    let wave_sys = m.insert_leaf(LeafSystem::new(SquareWave::build));
    m.leaf_mut(wave_sys)?.inputs.set_scalar("amplitude", 50.0)?;
    m.leaf_mut(wave_sys)?.inputs.set_scalar("freq", 0.1)?;
    m.add_subsystem(c, wave_sys, "wave_sys")?;
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    let i = &mut m.leaf_mut(msd)?.inputs;
    i.set_scalar("b", 80.0)?;
    i.set_scalar("m", 50.0)?;
    i.set_scalar("f", 0.0)?;
    m.add_subsystem(c, msd, "msd")?;
    m.connect(wave_sys, "signal", msd, "f")?;
    m.add_input_port(c, "amp", "wave_sys", "amplitude", "amplitude of wave")?;
    m.add_output_port(c, "out", "msd", "x1", "position")?;
    m.add_output_port(c, "signal", "wave_sys", "signal", "signal from wave")?;
    Ok(c)
}

fn root(sim: &Simulation, name: &str) -> Result<SystemId, DynError> {
    sim.model()
        .root_by_name(name)
        .ok_or(DynError::UnknownSystem(name.into()))
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// #1 Cfg `configFileRoundTripAndMemorySafety` (the retain-cycle block is n/a: nothing is reference counted).
#[test]
fn config_file_round_trip() -> Result<(), DynError> {
    let vdp_path = TempFile::new("vdp");
    let mut sim = Simulation::new();
    let sys = sim.model_mut().insert_leaf(LeafSystem::new(VanDerPol::build));
    sim.model_mut().add_root(sys, None)?;
    sim.model_mut().leaf_mut(sys)?.inputs.set_scalar("a", 1.234)?;
    sim.model_mut().store(sys, "x")?;
    sim.save_config(&vdp_path.0)?;

    let mut loaded_sim = Simulation::new();
    loaded_sim.load_config(&vdp_path.0, &Registry::built_in())?;
    let v = root(&loaded_sim, "vanderpol")?;
    assert!(loaded_sim.model().leaf(v)?.inputs.get_scalar("a")? == 1.234);
    assert!(loaded_sim.model().results(v)?.stores().iter().any(|s| s == "x"));

    // Composite config round-trip (`ControlledSpring`)
    let comp_path = TempFile::new("comp");
    let mut comp_sim = Simulation::new();
    let controlled = controlled_spring(comp_sim.model_mut())?;
    comp_sim.model_mut().add_root(controlled, Some("controlled_spring"))?;
    comp_sim.save_config(&comp_path.0)?;

    let mut loaded_comp_sim = Simulation::new();
    loaded_comp_sim.load_config(&comp_path.0, &Registry::built_in())?;
    assert_eq!(
        json(&loaded_comp_sim.config_json()?),
        json(&comp_sim.config_json()?),
        "same file again"
    );
    loaded_comp_sim.simulate(2.0, 0.1, Solver::rk4())?;
    let c = root(&loaded_comp_sim, "controlled_spring")?;
    let out_val = loaded_comp_sim.model().set(c, SetKind::Outputs)?.get_scalar("out")?;
    assert!((out_val - 0.3240587706226495).abs() < 1e-10);

    // A JSON boolean where a number is expected is `InvalidConfiguration`. Swift's file also lacks
    // `module`, which alone fails; the second file has it, so the boolean is what fails.
    let mut bad_sim = Simulation::new();
    let bad = r#"{"systems":{"vdp":{"type":"VanDerPol","inputs":{"a":true}}}}"#;
    assert!(matches!(
        bad_sim.load_config_json(bad, &Registry::built_in()),
        Err(DynError::InvalidConfiguration(_))
    ));
    let bad =
        format!(r#"{{"systems":{{"vdp":{{"type":"VanDerPol","module":"{DEFAULT_MODULE}","inputs":{{"a":true}}}}}}}}"#);
    let err = bad_sim.load_config_json(&bad, &Registry::built_in()).err();
    assert_eq!(
        err,
        Some(DynError::InvalidConfiguration("Invalid input value for 'a'".into()))
    );
    assert!(
        bad_sim.model().roots().is_empty(),
        "a failed load leaves the simulation as it was"
    );
    Ok(())
}

/// #18 Reg `customSystemsLoadThroughACopiedRegistry`.
#[test]
fn custom_systems_load_through_a_copied_registry() -> Result<(), DynError> {
    let path = TempFile::new("registry");
    let mut sim = Simulation::new();
    let sys = sim.model_mut().insert_leaf(LeafSystem::new(InOutTestSystem::build));
    sim.model_mut().add_root(sys, Some("params"))?;
    sim.model_mut().leaf_mut(sys)?.inputs.set_scalar("input_scalar", 4.5)?;
    sim.save_config(&path.0)?;

    assert!(Simulation::new().load_config(&path.0, &Registry::built_in()).is_err());

    let (module, ty) = (
        sim.model().module_name(sys)?.to_string(),
        sim.model().type_name(sys)?.to_string(),
    );
    let mut registry = Registry::built_in();
    registry.register(&module, &ty, || Ok(LeafSystem::new(InOutTestSystem::build)));
    let mut loaded = Simulation::new();
    loaded.load_config(&path.0, &registry)?;
    let p = root(&loaded, "params")?;
    assert!(loaded.model().behaviour::<InOutTestSystem>(p).is_ok());
    assert!(loaded.model().leaf(p)?.inputs.get_scalar("input_scalar")? == 4.5);

    // Registering on the copy left the built-in table untouched.
    assert!(Registry::built_in().make_system(&module, &ty).is_err());
    Ok(())
}

/// A file as Apple's `JSONSerialization` (`.prettyPrinted, .sortedKeys`) writes it (`" : "`, empty arrays split
/// over lines, integral doubles as integers; inputs left at their defaults omitted). It loads and runs.
#[test]
fn swift_written_file_loads() -> Result<(), DynError> {
    let swift = r#"{
  "systems" : {
    "pid" : {
      "connections" : [
        [
          "outsig",
          "plant",
          "f"
        ]
      ],
      "inputs" : {
        "i" : 2,
        "p" : 1,
        "plim" : 400,
        "refsig" : 1,
        "stepsize" : 0.29999999999999999
      },
      "module" : "pysim.systems.defaultsystemcollection1",
      "stores" : [
        "outsig"
      ],
      "type" : "DiscretePID"
    },
    "plant" : {
      "connections" : [
        [
          "x1",
          "pid",
          "insig"
        ]
      ],
      "inputs" : {
        "b" : 50,
        "f" : 0,
        "k" : 50,
        "m" : 100
      },
      "module" : "pysim.systems.defaultsystemcollection1",
      "stores" : [

      ],
      "type" : "MassSpringDamper"
    }
  }
}"#;
    let mut sim = Simulation::new();
    sim.load_config_json(swift, &Registry::built_in())?;
    let pid = root(&sim, "pid")?;
    assert_eq!(sim.model().leaf(pid)?.inputs.get_scalar("stepsize")?, 0.3);
    assert_eq!(sim.model().connections(root(&sim, "plant")?)?.len(), 1);
    assert!(sim.model().behaviour::<DiscretePID>(pid).is_ok());
    sim.simulate(1.0, 0.1, Solver::rk4())?;
    assert_eq!(sim.model().results(pid)?.len(), 11);
    Ok(())
}

/// Swift's reader where it is lenient (wrongly typed optional parts are ignored) and where it is strict.
#[test]
fn lenient_and_strict_corners_follow_swift() -> Result<(), DynError> {
    let reg = Registry::built_in();
    let file = |body: &str| {
        format!(
            r#"{{"systems":{{"a":{{"type":"Adder","module":"{DEFAULT_MODULE}"{body}}},"b":{{"type":"Adder3D","module":"x"}}}}}}"#
        )
    };
    let mut sim = Simulation::new();
    // `stores` not all strings and `connections` not all arrays: ignored, as Swift's `as?` casts.
    sim.load_config_json(
        &file(r#","stores":["output1",3],"connections":[["output1","b","input1"],1]"#),
        &reg,
    )?;
    let a = root(&sim, "a")?;
    assert!(sim.model().results(a)?.stores().is_empty());
    assert!(sim.model().connections(a)?.is_empty());
    // An element index given as a boolean or a real is Swift's `NSNumber.intValue` (1, truncated).
    let vec_file = r#"{"systems":{"s":{"type":"Adder3D","module":"m","connections":[["output1","t","input1",true]]},
        "t":{"type":"Adder","module":"m"}}}"#;
    sim.load_config_json(vec_file, &reg)?;
    let s = root(&sim, "s")?;
    assert_eq!(sim.model().connections(s)?.first().and_then(|c| c.element), Some(1));
    // Strict: a short connection row, an unknown target, a missing `systems`, a non-object system.
    for bad in [
        file(r#","connections":[["output1","b"]]"#),
        file(r#","connections":[["output1","zzz","input1"]]"#),
        r#"{"system":{}}"#.to_string(),
        r#"{"systems":{"a":3}}"#.to_string(),
    ] {
        assert!(
            matches!(sim.load_config_json(&bad, &reg), Err(DynError::InvalidConfiguration(_))),
            "{bad}"
        );
    }
    assert!(matches!(
        Simulation::new().load_config("/nonexistent/x.json", &reg),
        Err(DynError::FileReadFailed(_))
    ));
    Ok(())
}

/// Saving: non-finite values are refused with Swift's message; a connection out of the composite is refused; element
/// indices and nested ports are written in Swift's shape.
#[test]
fn saving_refuses_what_swift_cannot_represent() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let msd = sim.model_mut().insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(msd, Some("plant"))?;
    sim.model_mut().leaf_mut(msd)?.inputs.set_scalar("k", f64::NAN)?;
    let err = sim.config_json().err();
    assert_eq!(
        err,
        Some(DynError::InvalidConfiguration(
            "Cannot serialize non-finite value (nan) for 'k'".into()
        ))
    );

    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let comp = controlled_spring(m)?;
    m.add_root(comp, Some("cs"))?;
    let outside = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.add_root(outside, Some("outside"))?;
    let msd = m.child_by_name(comp, "msd")?;
    m.connect(msd, "x1", outside, "f")?;
    assert!(matches!(sim.config_json(), Err(DynError::InvalidConfiguration(_))));

    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let a = m.insert_leaf(LeafSystem::new(sarita_sim_dynamics::library::Adder3D::build));
    let b = m.insert_leaf(LeafSystem::new(sarita_sim_dynamics::library::Adder::build));
    m.add_root(a, Some("a"))?;
    m.add_root(b, Some("b"))?;
    m.connect_element(a, "output1", b, "input2", 2)?;
    let doc = json(&sim.config_json()?);
    assert_eq!(
        doc.pointer("/systems/a/connections/0"),
        Some(&json(r#"["output1","b","input2",2]"#))
    );
    assert_eq!(doc.pointer("/systems/a/inputs/input1"), Some(&json("[0,0,0]")));
    Ok(())
}
