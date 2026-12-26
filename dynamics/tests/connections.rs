// Copyright (c) 2026 the Sarita project authors

//! Unit tests for connections: every form Swift supports (scalar, vector, matrix, vector element; from
//! outputs, states, ders and composite output ports), every error at connect time with Swift's message, and the
//! kind and shape re-check, NaN guard and element bounds at every transfer.

use sarita_sim_dynamics::{BareSystem, DynError, LeafSystem, Model, SetKind, SystemId};

fn bare(m: &mut Model) -> SystemId {
    m.insert_leaf(LeafSystem::new(|_| BareSystem))
}

/// A source with scalar `s`, vector `v` (3), matrix `mx` (2 × 3) outputs, state `x`/`dx`; a target with inputs of
/// each kind.
fn pair(m: &mut Model) -> Result<(SystemId, SystemId), DynError> {
    let (a, b) = (bare(m), bare(m));
    let d = m.leaf_mut(a)?;
    d.output("s", 1.5, "");
    d.output_vector("v", 3, &[1.0, 2.0, 3.0], "");
    d.output_matrix("mx", 2, 3, &[vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]], "");
    d.state("x", "dx", 7.0, "");
    d.ders.set_scalar("dx", -7.0)?;
    let d = m.leaf_mut(b)?;
    d.input("si", 0.0, "");
    d.input_vector("vi", 3, &[], "");
    d.input_vector("v2", 2, &[], "");
    d.input_matrix("mi", 2, 3, &[], "");
    d.input_matrix("m32", 3, 2, &[], "");
    Ok((a, b))
}

fn msg(r: Result<(), DynError>) -> String {
    r.err().map(|e| e.to_string()).unwrap_or_default()
}

#[test]
fn every_form_copies_once_at_connect_and_then_at_every_transfer() -> Result<(), DynError> {
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "v", b, "vi")?;
    m.connect(a, "mx", b, "mi")?;
    m.connect_element(a, "v", b, "si", 2)?;
    let i = &m.leaf(b)?.inputs;
    assert_eq!((i.get_vector("vi")?, i.get_scalar("si")?), (&[1.0, 2.0, 3.0][..], 3.0));
    assert_eq!(i.get_matrix("mi")?, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    m.leaf_mut(a)?.outputs.set_vector("v", &[9.0, 8.0, 7.0])?;
    m.leaf_mut(a)?.outputs.set_matrix("mx", &[0.5; 6])?;
    m.copy_outputs(a)?;
    let i = &m.leaf(b)?.inputs;
    assert_eq!((i.get_vector("vi")?, i.get_scalar("si")?), (&[9.0, 8.0, 7.0][..], 7.0));
    assert_eq!(i.get_matrix("mi")?, &[0.5; 6]);
    let c = m.connections(a)?;
    assert_eq!(c.len(), 3);
    assert_eq!((c[0].element, c[2].element), (None, Some(2)));
    Ok(())
}

#[test]
fn sources_resolve_outputs_then_states_then_ders_and_composite_outputs() -> Result<(), DynError> {
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "x", b, "si")?;
    assert_eq!(m.leaf(b)?.inputs.get_scalar("si")?, 7.0);
    m.connect(a, "dx", b, "si")?;
    assert_eq!(m.connections(a)?[1].source_set, SetKind::Ders);
    m.copy_outputs(a)?; // fan-in: the later connection wins
    assert_eq!(m.leaf(b)?.inputs.get_scalar("si")?, -7.0);

    let comp = m.insert_composite();
    m.add_port_out_vector(comp, "pv", &[4.0, 5.0], "")?;
    m.connect(comp, "pv", b, "v2")?;
    assert_eq!(m.leaf(b)?.inputs.get_vector("v2")?, &[4.0, 5.0]);
    m.connect_element(comp, "pv", b, "si", 1)?;
    assert_eq!(m.leaf(b)?.inputs.get_scalar("si")?, 5.0);
    let r = m.connect(comp, "missing", b, "si");
    assert!(matches!(r, Err(DynError::UnknownVariable(_))));
    Ok(())
}

#[test]
fn connect_errors_carry_swift_kinds_and_messages() -> Result<(), DynError> {
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    let r = m.connect(a, "nope", b, "si");
    assert_eq!(
        msg(r),
        "Unknown variable: Could not find output, state, or der 'nope' in source system"
    );
    let r = m.connect(a, "s", b, "nope");
    assert_eq!(
        msg(r),
        "Unknown variable: Could not find match for output in input system ('nope')"
    );
    let r = m.connect(a, "s", b, "vi");
    assert_eq!(
        msg(r),
        "Type mismatch: Could not find match for output 's' (scalar) in input 'vi' (vector)"
    );
    let r = m.connect(a, "v", b, "v2");
    assert_eq!(
        msg(r),
        "Dimension mismatch: Vector connection dimension mismatch: 3 vs 2"
    );
    let r = m.connect(a, "mx", b, "m32");
    assert_eq!(
        msg(r),
        "Dimension mismatch: Matrix connection dimension mismatch for 'mx' -> 'm32'"
    );
    let r = m.connect_element(a, "s", b, "si", 0);
    assert_eq!(msg(r), "Type mismatch: Cannot index non-vector variable 's'");
    let r = m.connect_element(a, "v", b, "vi", 0);
    let want = "Type mismatch: Indexed vector element from 'v' can only connect to a scalar input";
    assert_eq!(msg(r), want);
    let r = m.connect_element(a, "v", b, "si", 3);
    assert!(matches!(r, Err(DynError::IndexOutOfBounds { index: 3, count: 3, .. })));
    let r = m.connect_element(a, "v", b, "si", -1);
    assert!(matches!(
        r,
        Err(DynError::IndexOutOfBounds {
            index: -1,
            count: 3,
            ..
        })
    ));
    assert!(m.connections(a)?.is_empty(), "a failed connect adds nothing");
    Ok(())
}

#[test]
fn nan_is_rejected_at_transfer_but_copied_at_connect() -> Result<(), DynError> {
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.leaf_mut(a)?.outputs.set_scalar("s", f64::NAN)?;
    m.connect(a, "s", b, "si")?; // Swift's initial copy has no NaN check
    assert!(m.leaf(b)?.inputs.get_scalar("si")?.is_nan());
    assert!(matches!(m.copy_outputs(a), Err(DynError::NanOutput(ref n)) if n == "s"));

    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect_element(a, "v", b, "si", 1)?;
    m.connect(a, "mx", b, "mi")?;
    m.leaf_mut(a)?.outputs.set_vector("v", &[0.0, f64::NAN, 0.0])?;
    assert!(matches!(m.copy_outputs(a), Err(DynError::NanOutput(ref n)) if n == "v[1]"));
    m.leaf_mut(a)?.outputs.set_vector("v", &[0.0, 1.0, f64::NAN])?; // other elements are not looked at
    m.leaf_mut(a)?
        .outputs
        .set_matrix("mx", &[0.0, 0.0, 0.0, 0.0, 0.0, f64::NAN])?;
    assert!(matches!(m.copy_outputs(a), Err(DynError::NanOutput(ref n)) if n == "mx"));
    Ok(())
}

#[test]
fn kind_and_shape_are_checked_again_at_every_transfer() -> Result<(), DynError> {
    // Swift looks both ends up by name in every closure; a re-registered variable fails like a typed get/set.
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "v", b, "vi")?;
    m.leaf_mut(a)?.outputs.register_scalar("v", 1.0, "");
    assert_eq!(msg(m.copy_outputs(a)), "Type mismatch: Variable 'v' is a scalar");

    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "v", b, "vi")?;
    m.leaf_mut(a)?.outputs.register_vector("v", 2, &[1.0, 2.0], "");
    assert_eq!(
        msg(m.copy_outputs(a)),
        "Dimension mismatch: Dimension mismatch in assignment"
    );

    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "mx", b, "mi")?;
    m.leaf_mut(a)?.outputs.register_matrix("mx", 3, 2, &[], "");
    assert_eq!(msg(m.copy_outputs(a)), "Dimension mismatch: Row size outside boundary");
    m.leaf_mut(a)?.outputs.register_matrix("mx", 2, 2, &[], "");
    assert_eq!(
        msg(m.copy_outputs(a)),
        "Dimension mismatch: Column size outside boundary"
    );

    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect_element(a, "v", b, "si", 2)?;
    m.leaf_mut(a)?.outputs.register_vector("v", 2, &[1.0, 2.0], "");
    let r = m.copy_outputs(a);
    assert!(matches!(r, Err(DynError::IndexOutOfBounds { index: 2, count: 2, .. })));
    m.leaf_mut(b)?.inputs.register_vector("si", 1, &[], ""); // the target changed kind as well
    m.leaf_mut(a)?.outputs.register_vector("v", 3, &[1.0, 2.0, 3.0], "");
    assert_eq!(msg(m.copy_outputs(a)), "Type mismatch: Variable 'si' is a vector");
    Ok(())
}

#[test]
fn transfers_bump_revisions_only_on_change() -> Result<(), DynError> {
    let mut m = Model::new();
    let (a, b) = pair(&mut m)?;
    m.connect(a, "mx", b, "mi")?;
    let r0 = m.value_revision(b)?;
    m.copy_outputs(a)?;
    assert_eq!(m.value_revision(b)?, r0);
    m.leaf_mut(a)?.outputs.set_matrix("mx", &[2.0; 6])?;
    m.copy_outputs(a)?;
    assert_ne!(m.value_revision(b)?, r0);
    Ok(())
}
