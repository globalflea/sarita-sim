// Copyright (c) 2026 the Sarita project authors

//! Unit tests: the parameter set (every kind, errors with Swift's messages, revision) and the error enum's
//! messages (Swift `SimError.description`).

use std::collections::BTreeMap;

use sarita_sim_dynamics::{DynError, ParKind, ParameterSet};

#[test]
fn parameters_every_kind_errors_and_revision() -> Result<(), DynError> {
    let mut p = ParameterSet::new();
    p.register_string("file", "a.txt", "input file");
    p.register_vector("v", &[1.0], "");
    p.register_matrix("m", &[vec![1.0, 2.0], vec![3.0]], "ragged is allowed");
    p.register_map("map", BTreeMap::from([("a".into(), 1.0)]), "");
    p.register_vector_map("vm", BTreeMap::new(), "");
    assert_eq!(p.all_names().collect::<Vec<_>>(), ["file", "v", "m", "map", "vm"]);
    assert_eq!((p.get_string("file")?, p.get_vector("v")?), ("a.txt", &[1.0][..]));
    assert_eq!(p.get_matrix("m")?.len(), 2);
    assert_eq!(p.kind("vm"), Some(ParKind::VectorMap));
    let r0 = p.revision();
    p.set_string("file", "a.txt")?;
    p.set_map("map", BTreeMap::from([("a".into(), 1.0)]))?;
    assert_eq!(p.revision(), r0);
    p.set_vector_map("vm", BTreeMap::from([("k".into(), vec![2.0])]))?;
    assert_eq!(p.revision(), r0 + 1);
    assert_eq!(p.get_vector_map("vm")?.get("k"), Some(&vec![2.0]));
    fn not_a<T>(m: &str) -> Result<T, DynError> {
        Err(DynError::TypeMismatch(m.to_string()))
    }
    assert_eq!(
        p.get_vector("file").map(<[f64]>::to_vec),
        not_a("Parameter 'file' is not a vector")
    );
    assert_eq!(
        p.set_vector_map("m", BTreeMap::new()),
        not_a("Parameter 'm' is not a vector map")
    );
    assert_eq!(
        p.get_string("zzz").map(str::to_string),
        Err(DynError::UnknownParameter("zzz".into()))
    );
    assert_eq!(p.description("zzz"), Err(DynError::UnknownParameter("zzz".into())));
    // Re-registering as another kind keeps the place in the order and bumps.
    p.register_vector("file", &[], "now a vector");
    assert_eq!(p.all_names().next(), Some("file"));
    assert_eq!(p.revision(), r0 + 2);
    assert!(
        p.to_string()
            .starts_with("file: now a vector\nv: \nm: ragged is allowed")
    );
    Ok(())
}

#[test]
fn error_messages_follow_swift_description() {
    let cases = [
        (DynError::UnknownVariable("x".into()), "Unknown variable: x"),
        (DynError::UnknownParameter("p".into()), "Unknown parameter: p"),
        (DynError::UnknownSystem("s".into()), "Unknown system: s"),
        (DynError::TypeMismatch("t".into()), "Type mismatch: t"),
        (DynError::DimensionMismatch("d".into()), "Dimension mismatch: d"),
        (
            DynError::IndexOutOfBounds {
                name: "v".into(),
                index: -1,
                count: 3,
            },
            "Index -1 for 'v' out of range (size 3)",
        ),
        (
            DynError::NanOutput("o".into()),
            "NaN output from connected variable 'o'",
        ),
        (DynError::InvalidConfiguration("c".into()), "Invalid configuration: c"),
        (DynError::FileReadFailed("/f".into()), "Failed to read file at path: /f"),
    ];
    for (e, s) in cases {
        assert_eq!(e.to_string(), s);
    }
}
