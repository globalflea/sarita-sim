// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Swift's registry test #19 and registry copies; no feature needed. The
//! configuration-file tests (#1, #18) are in `swift_config_files.rs` (feature `serde`).

mod common;

use common::systems::InOutTestSystem;
use sarita_sim_dynamics::system::{DEFAULT_MODULE, PYTHON_MODULE};
use sarita_sim_dynamics::{DynError, LeafSystem, MadeSystem, Registry};

/// #19 Reg `builtInsResolve`.
#[test]
fn built_ins_resolve() -> Result<(), DynError> {
    let made = |r: &Registry, module: &str, ty: &str| -> Result<(String, String), DynError> {
        match r.make_system(module, ty)? {
            MadeSystem::Leaf(l) => Ok((l.type_name().to_string(), l.module_name().to_string())),
            MadeSystem::Composite => Ok(("CompositeSystem".into(), String::new())),
        }
    };
    // `is VanDerPol` / `is PyVanDerPol`: the same type name, told apart by the module.
    let vdp = made(&Registry::built_in(), DEFAULT_MODULE, "VanDerPol")?;
    assert_eq!(vdp, ("VanDerPol".to_string(), DEFAULT_MODULE.to_string()));
    let py = made(&Registry::built_in(), PYTHON_MODULE, "VanDerPol")?;
    assert_eq!(py, ("VanDerPol".to_string(), PYTHON_MODULE.to_string()));
    let comp = made(&Registry::new(), "pysim.compositesystem", "CompositeSystem")?;
    assert_eq!(comp.0, "CompositeSystem");
    // Swift's lookup order and messages: the type-only key is the last registration (kept for parity).
    let msd = made(&Registry::built_in(), "some.other.module", "MassSpringDamper")?;
    assert_eq!(msd, ("MassSpringDamper".to_string(), PYTHON_MODULE.to_string()));
    let err = Registry::new().make_system("m", "Nope").err();
    assert_eq!(
        err,
        Some(DynError::InvalidConfiguration(
            "Unregistered system type 'Nope' in module 'm'".into()
        ))
    );
    Ok(())
}

/// Registering on a copy leaves the original untouched (the registry is a plain value).
#[test]
fn copying_a_registry_keeps_registrations_apart() {
    let original = Registry::built_in();
    let mut copy = original.clone();
    copy.register(DEFAULT_MODULE, "InOutTestSystem", || {
        Ok(LeafSystem::new(InOutTestSystem::build))
    });
    assert!(copy.contains(DEFAULT_MODULE, "InOutTestSystem"));
    assert!(copy.contains("any.module", "InOutTestSystem"), "the type-only key");
    assert!(!original.contains(DEFAULT_MODULE, "InOutTestSystem"));
    assert!(copy.contains(DEFAULT_MODULE, "VanDerPol"));
}
