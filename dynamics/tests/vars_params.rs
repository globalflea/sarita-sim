// Copyright (c) 2026 the Sarita project authors

//! Unit tests: every variable kind and shape, keys, descriptors and the table format, every error path with
//! Swift's message, the revision rules, and packing. Parameters and the error enum: `params_errors.rs`.

use sarita_sim_dynamics::vars::{format_g3, format_number};
use sarita_sim_dynamics::{DynError, LeafData, Shape, VarKind, VariableSet};

#[test]
fn scalar_vector_matrix_registration_and_access() -> Result<(), DynError> {
    let mut v = VariableSet::new();
    let s = v.register_scalar("s", 1.5, "a scalar");
    let vec = v.register_vector("v", 3, &[1.0, 2.0], "a vector"); // padded with zeros
    let m = v.register_matrix("m", 2, 3, &[vec![1.0, 2.0, 3.0, 9.0], vec![4.0]], "a matrix"); // cut and padded
    assert_eq!(
        (v.shape(s), v.shape(vec), v.shape(m)),
        (Some(Shape::Scalar), Some(Shape::Vector(3)), Some(Shape::Matrix(2, 3)))
    );
    assert_eq!(v.get_scalar("s")?, 1.5);
    assert_eq!(v.get(s), 1.5);
    assert_eq!(v.get_vector(vec)?, &[1.0, 2.0, 0.0]);
    assert_eq!(v.get_matrix("m")?, &[1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
    assert_eq!(v.matrix_rows(m)?, vec![vec![1.0, 2.0, 3.0], vec![4.0, 0.0, 0.0]]);
    assert_eq!((v.vector_count("v"), v.matrix_dimensions("m")), (Some(3), Some((2, 3))));
    assert_eq!((v.vector_count("m"), v.matrix_dimensions("v")), (None, None));
    assert_eq!(
        (v.kind("s"), v.kind("v"), v.kind("m"), v.kind("x")),
        (
            Some(VarKind::Scalar),
            Some(VarKind::Vector),
            Some(VarKind::Matrix),
            None
        )
    );

    v.set_scalar(s, -2.0)?;
    v.set_vector("v", &[7.0, 8.0, 9.0])?;
    v.set_matrix(m, &[6.0, 5.0, 4.0, 3.0, 2.0, 1.0])?;
    v.set_matrix_rows("m", &[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]])?;
    assert_eq!(
        (v.get(s), v.get_vector("v")?, v.get_matrix(m)?),
        (-2.0, &[7.0, 8.0, 9.0][..], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0][..])
    );
    assert_eq!(v.slot("v"), Some(vec));
    assert!(v.contains("m") && !v.contains("x"));
    Ok(())
}

#[test]
fn names_by_kind_and_re_registration_as_another_kind() -> Result<(), DynError> {
    let mut v = VariableSet::new();
    v.register_matrix("m", 1, 1, &[], "");
    let a = v.register_scalar("a", 0.0, "");
    v.register_vector("w", 2, &[], "");
    v.register_scalar("b", 0.0, "");
    assert_eq!(v.all_names().collect::<Vec<_>>(), ["a", "b", "w", "m"]);
    // Same kind again: keeps its place; another kind: same slot, moved to the end of the new kind.
    v.register_scalar("a", 3.0, "again");
    assert_eq!(v.scalar_names().collect::<Vec<_>>(), ["a", "b"]);
    let a2 = v.register_vector("a", 2, &[1.0, 1.0], "now a vector");
    assert_eq!(a2, a, "the handle survives the kind change");
    assert_eq!(v.all_names().collect::<Vec<_>>(), ["b", "w", "a", "m"]);
    assert_eq!(v.get_vector(a)?, &[1.0, 1.0]);
    assert_eq!(
        v.get_scalar(a),
        Err(DynError::TypeMismatch("Variable 'a' is a vector".into()))
    );
    assert!(
        v.get(a).is_nan(),
        "the scalar hot path reads NaN for a non-scalar, like Swift's dynamic member"
    );
    assert_eq!(v.description("a")?, "now a vector");
    Ok(())
}

#[test]
fn error_paths_carry_swift_messages() {
    let mut v = VariableSet::new();
    v.register_scalar("s", 0.0, "");
    v.register_vector("v", 2, &[], "");
    v.register_matrix("m", 2, 2, &[], "");
    fn tm<T>(m: &str) -> Result<T, DynError> {
        Err(DynError::TypeMismatch(m.to_string()))
    }
    assert_eq!(v.get_scalar("v"), tm("Variable 'v' is a vector"));
    assert_eq!(v.get_scalar("m"), tm("Variable 'm' is a Matrix"));
    assert_eq!(v.get_vector("s").map(<[f64]>::to_vec), tm("Variable 's' is a scalar"));
    assert_eq!(v.set_matrix("v", &[0.0; 4]), tm("Variable 'v' is a vector"));
    assert_eq!(v.get_scalar("nope"), Err(DynError::UnknownVariable("nope".into())));
    assert_eq!(v.description("nope"), Err(DynError::UnknownVariable("nope".into())));
    fn dm<T>(m: &str) -> Result<T, DynError> {
        Err(DynError::DimensionMismatch(m.to_string()))
    }
    assert_eq!(v.set_vector("v", &[1.0]), dm("Dimension mismatch in assignment"));
    assert_eq!(v.set_matrix_rows("m", &[[1.0, 2.0]]), dm("Row size outside boundary"));
    assert_eq!(
        v.set_matrix_rows("m", &[vec![1.0, 2.0], vec![3.0]]),
        dm("Column size outside boundary")
    );
    assert_eq!(v.set_matrix("m", &[1.0; 3]), dm("Matrix size outside boundary"));
    let mut other = VariableSet::new();
    let foreign = other.register_scalar("x", 0.0, "");
    let _ = other.register_scalar("y", 0.0, "");
    let mut empty = VariableSet::new();
    assert!(matches!(empty.set(foreign, 1.0), Err(DynError::UnknownVariable(_))));
    assert!(empty.get(foreign).is_nan());
}

#[test]
fn revision_bumps_on_registration_and_on_changed_values_only() -> Result<(), DynError> {
    let mut v = VariableSet::new();
    let s = v.register_scalar("s", 1.0, "");
    let w = v.register_vector("w", 2, &[1.0, 2.0], "");
    let r0 = v.revision();
    v.set(s, 1.0)?;
    v.set_vector(w, &[1.0, 2.0])?;
    assert_eq!(v.revision(), r0, "equal writes do not bump");
    v.set_vector(w, &[1.0, 2.5])?;
    assert_eq!(v.revision(), r0 + 1);
    v.set_vector(w, &[f64::NAN, 2.5])?;
    v.set_vector(w, &[f64::NAN, 2.5])?;
    assert_eq!(
        v.revision(),
        r0 + 3,
        "NaN differs from itself: every NaN write bumps (D13, element-wise)"
    );
    v.register_scalar("s", 1.0, "");
    assert_eq!(v.revision(), r0 + 4, "a registration always bumps");
    // -0.0 == 0.0: no bump (Swift `!=` on Double).
    v.set(s, 0.0)?;
    let r = v.revision();
    v.set(s, -0.0)?;
    assert_eq!(v.revision(), r);
    Ok(())
}

#[test]
fn printf_conversions_match_c() {
    for (v, s) in [
        (1.0, "1.0"),
        (-3.0, "-3.0"),
        (999.0, "999.0"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
    ] {
        assert_eq!(format_number(v), s, "%.1f of {v}");
    }
    let g = [
        (1000.0, "1e+03"),
        (1.5, "1.5"),
        (0.1, "0.1"),
        (1234.5, "1.23e+03"),
        (0.0001234, "0.000123"),
        (1e-5, "1e-05"),
        (99950.0, "1e+05"),
        (12345.0, "1.23e+04"),
        (123.456, "123"),
        (-2.71234, "-2.71"),
        (0.125, "0.125"),
        (1e100, "1e+100"),
        (f64::NAN, "nan"),
        (f64::INFINITY, "inf"),
        (f64::NEG_INFINITY, "-inf"),
    ];
    for (v, s) in g {
        assert_eq!(format_g3(v), s, "%.3g of {v}");
    }
    assert_eq!(format_number(1000.0), "1e+03");
    assert_eq!(format_number(2.5), "2.5");
}

#[test]
fn table_layout_sorts_names_and_shows_each_shape() {
    let mut v = VariableSet::new();
    v.register_vector("vec", 2, &[0.5, 2.0], "first line\nsecond line");
    v.register_scalar("alpha", 12345.0, "big");
    v.register_matrix("mat", 3, 2, &[], "m");
    v.register_vector("empty", 0, &[], "nothing");
    let expected = [
        "      name     value  description",
        "----------  --------  -------------",
        "     alpha  1.23e+04  big",
        "     empty       ---  nothing",
        "       mat       3x2  m",
        "       vec       0.5  first line",
        "                 2.0  ",
    ]
    .join("\n");
    assert_eq!(v.to_string(), expected);
    let map = v.description_map();
    assert_eq!(map.get("vec"), Some(&"first line\nsecond line"));
}

#[test]
fn packing_follows_binding_order_and_kinds() {
    let mut d = LeafData::default();
    d.state_vector("v", "dv", 2, &[1.0, 2.0], "");
    d.state("s", "ds", 3.0, "");
    d.state_matrix("m", "dm", (2, 2), &[vec![4.0, 5.0], vec![6.0, 7.0]], "");
    let mut x = Vec::new();
    d.pack_states(&mut x);
    assert_eq!(x, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    // Re-binding `s` moves it to the end of the packing order (Swift `recordStateBinding`).
    d.state("s", "ds", 3.0, "");
    let mut y = Vec::new();
    d.pack_states(&mut y);
    assert_eq!(y, [1.0, 2.0, 4.0, 5.0, 6.0, 7.0, 3.0]);
    let mut off = 0;
    d.unpack_states(&[9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0], &mut off);
    assert_eq!(off, 7);
    let mut z = Vec::new();
    d.pack_states(&mut z);
    assert_eq!(z, [9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0]);
    // A short buffer stops unpacking silently, as Swift.
    let mut off = 0;
    d.unpack_states(&[0.0, 0.0, 0.0], &mut off);
    assert_eq!(off, 2, "the vector fits, the 2x2 matrix does not");
    // A derivative re-registered as a scalar packs as nothing, so ders and states differ in length.
    d.ders.register_scalar("dv", 0.0, "");
    let (mut s, mut dd) = (Vec::new(), Vec::new());
    d.pack_states(&mut s);
    d.pack_ders(&mut dd);
    assert_eq!((s.len(), dd.len()), (7, 5));
    // Discrete systems pack nothing; their ders are copied into the states instead.
    d.set_discrete(true);
    let mut e = Vec::new();
    d.pack_states(&mut e);
    assert!(e.is_empty());
}

#[test]
fn discrete_copy_moves_each_der_into_its_state() -> Result<(), DynError> {
    let mut d = LeafData::default();
    let (s, ds) = d.state("s", "ds", 1.0, "");
    let (v, dv) = d.state_vector("v", "dv", 2, &[], "");
    d.ders.set(ds, 5.0)?;
    d.ders.set_vector(dv, &[6.0, 7.0])?;
    d.copy_discrete_der_to_state();
    assert_eq!((d.states.get(s), d.states.get_vector(v)?), (5.0, &[6.0, 7.0][..]));
    Ok(())
}
