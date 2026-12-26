// Copyright (c) 2026 the Sarita project authors

//! Unit tests for composite ports: each port kind in and out, Swift's
//! initial-value rules and descriptors, element out-ports, the error paths with Swift's messages, the re-check at
//! every transfer, nesting three levels deep, and parameter forwarding with its revisions.

mod common;

use std::collections::BTreeMap;

use common::systems::{InOutTestSystem, ParameterTestSystem};
use sarita_sim_dynamics::{
    BareSystem, COMPOSITE_MODULE, DynError, LeafSystem, Model, PortTarget, PortValue, SetKind, Simulation, Solver,
    SystemId, VarKind,
};

fn bare_with_inputs(m: &mut Model) -> Result<SystemId, DynError> {
    let b = m.insert_leaf(LeafSystem::new(|_| BareSystem));
    let d = m.leaf_mut(b)?;
    d.input("s", 0.0, "");
    d.input_vector("v", 3, &[], "");
    d.input_matrix("mx", 2, 2, &[], "");
    d.output_vector("ov", 3, &[1.0, 2.0, 3.0], "");
    Ok(b)
}

fn msg(r: Result<(), DynError>) -> String {
    r.err().map(|e| e.to_string()).unwrap_or_default()
}

#[test]
fn scalar_in_port_initial_value_rule_and_descriptor() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let (b, k) = (bare_with_inputs(&mut m)?, bare_with_inputs(&mut m)?);
    m.add_subsystem(c, b, "b")?;
    m.add_subsystem(c, k, "k")?;
    m.leaf_mut(b)?.inputs.set_scalar("s", 4.0)?;
    m.add_port_in(c, "zero", 0.0, "z")?;
    m.connect_port_in(c, "zero", b, "s")?; // port 0, child non-zero: the port takes the child's value
    assert_eq!(m.set(c, SetKind::Inputs)?.get_scalar("zero")?, 4.0);
    m.add_port_in(c, "set", 2.5, "")?;
    m.connect_port_in(c, "set", k, "s")?; // otherwise the child takes the port's value
    assert_eq!(m.leaf(k)?.inputs.get_scalar("s")?, 2.5);
    let d = &m.composite(c)?.in_ports()["zero"];
    assert_eq!(
        (d.kind, d.scalar_value, d.description.as_str()),
        (VarKind::Scalar, Some(4.0), "z")
    );
    let target = PortTarget {
        subsystem: "b".to_string(),
        target: "s".to_string(),
    };
    assert_eq!(d.connections, vec![target]);
    m.set_mut(c, SetKind::Inputs)?.set_scalar("zero", -1.0)?;
    m.copy_outputs(c)?;
    assert_eq!(m.leaf(b)?.inputs.get_scalar("s")?, -1.0);
    assert_eq!(m.module_name(c)?, COMPOSITE_MODULE);
    Ok(())
}

#[test]
fn vector_and_matrix_in_ports_reshape_to_the_child_or_write_it() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let (b, k) = (bare_with_inputs(&mut m)?, bare_with_inputs(&mut m)?);
    m.add_subsystem(c, b, "b")?;
    m.add_subsystem(c, k, "k")?;
    m.leaf_mut(b)?.inputs.set_vector("v", &[0.0, 0.0, 1.0])?;
    m.add_port_in_vector(c, "short", &[5.0], "d")?; // another length: re-registered with the child's values
    m.connect_port_in(c, "short", b, "v")?;
    assert_eq!(m.set(c, SetKind::Inputs)?.get_vector("short")?, &[0.0, 0.0, 1.0]);
    assert_eq!(
        m.composite(c)?.in_ports()["short"].vector_value,
        Some(vec![0.0, 0.0, 1.0])
    );
    assert_eq!(m.set(c, SetKind::Inputs)?.description("short")?, "d");
    m.add_port_in_vector(c, "full", &[7.0, 8.0, 9.0], "")?; // same length, non-zero: written to the child
    m.connect_port_in(c, "full", k, "v")?;
    assert_eq!(m.leaf(k)?.inputs.get_vector("v")?, &[7.0, 8.0, 9.0]);

    m.add_port_in_matrix(c, "empty", &[], "")?; // 0 × 0, then the child's 2 × 2
    m.connect_port_in(c, "empty", b, "mx")?;
    assert_eq!(m.set(c, SetKind::Inputs)?.matrix_dimensions("empty"), Some((2, 2)));
    m.add_port_in_matrix(c, "mat", &[vec![1.0, 2.0], vec![3.0, 4.0]], "")?;
    m.connect_port_in(c, "mat", k, "mx")?;
    assert_eq!(m.leaf(k)?.inputs.get_matrix("mx")?, &[1.0, 2.0, 3.0, 4.0]);
    m.set_mut(c, SetKind::Inputs)?
        .set_matrix("mat", &[4.0, 3.0, 2.0, 1.0])?;
    m.copy_outputs(c)?;
    assert_eq!(m.leaf(k)?.inputs.get_matrix("mx")?, &[4.0, 3.0, 2.0, 1.0]);
    Ok(())
}

#[test]
fn out_ports_take_the_source_shape_and_elements() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let b = bare_with_inputs(&mut m)?;
    m.add_subsystem(c, b, "b")?;
    m.add_port_out_vector(c, "vec", &[], "")?;
    m.connect_port_out(c, "vec", b, "ov")?;
    assert_eq!(m.set(c, SetKind::Outputs)?.get_vector("vec")?, &[1.0, 2.0, 3.0]);
    m.leaf_mut(b)?
        .outputs
        .register_matrix("om", 1, 2, &[vec![6.0, 7.0]], "");
    m.add_port_out_matrix(c, "mat", &[], "")?;
    m.connect_port_out(c, "mat", b, "om")?;
    assert_eq!(m.set(c, SetKind::Outputs)?.matrix_dimensions("mat"), Some((1, 2)));
    assert_eq!(
        m.composite(c)?.out_ports()["mat"].matrix_value,
        Some(vec![vec![6.0, 7.0]])
    );
    m.add_port_out(c, "e2", 0.0, "")?;
    m.connect_port_out_element(c, "e2", b, "ov", 2)?;
    assert_eq!(m.set(c, SetKind::Outputs)?.get_scalar("e2")?, 3.0);
    m.leaf_mut(b)?.outputs.register_vector("ov", 2, &[8.0, 9.0], ""); // element 2 no longer exists
    let r = m.copy_outputs(c);
    assert_eq!(msg(r), "Dimension mismatch: Dimension mismatch in assignment"); // the whole-vector link fails first
    Ok(())
}

#[test]
fn an_out_of_range_element_link_is_skipped() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let b = bare_with_inputs(&mut m)?;
    m.add_subsystem(c, b, "b")?;
    m.add_port_out(c, "e2", 0.0, "")?;
    m.connect_port_out_element(c, "e2", b, "ov", 2)?;
    m.leaf_mut(b)?.outputs.register_vector("ov", 2, &[8.0, 9.0], "");
    m.copy_outputs(c)?;
    assert_eq!(m.set(c, SetKind::Outputs)?.get_scalar("e2")?, 3.0);
    Ok(())
}

#[test]
fn port_errors_carry_swift_kinds_and_messages() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let b = bare_with_inputs(&mut m)?;
    let stranger = bare_with_inputs(&mut m)?;
    m.add_subsystem(c, b, "b")?;
    m.add_port_in(c, "p", 0.0, "")?;
    m.add_port_out(c, "q", 0.0, "")?;
    let r = m.connect_port_in(c, "p", stranger, "s");
    assert_eq!(msg(r), "Unknown system: Argument is not a registered subsystem");
    let r = m.connect_port_in(c, "nope", b, "s");
    assert_eq!(
        msg(r),
        "Unknown variable: Could not find inport 'nope' in composite system"
    );
    let r = m.connect_port_in(c, "p", b, "nope");
    assert_eq!(msg(r), "Unknown variable: Could not find input 'nope' in subsystem 'b'");
    let r = m.connect_port_in(c, "p", b, "v");
    assert_eq!(
        msg(r),
        "Type mismatch: Inport 'p' (scalar) cannot connect to 'v' (vector)"
    );
    let r = m.connect_port_out(c, "nope", b, "ov");
    assert_eq!(
        msg(r),
        "Unknown variable: Could not find outport 'nope' in composite system"
    );
    let r = m.connect_port_out(c, "q", b, "nope");
    assert_eq!(
        msg(r),
        "Unknown variable: Could not find matching output/state/der 'nope' in subsystem 'b'"
    );
    let r = m.connect_port_out(c, "q", b, "ov"); // Swift reports a kind mismatch as unknownVariable
    assert!(matches!(r, Err(DynError::UnknownVariable(_))));
    let r = m.connect_port_out_element(c, "q", b, "ov", 3);
    assert!(matches!(r, Err(DynError::IndexOutOfBounds { index: 3, count: 3, .. })));
    m.leaf_mut(b)?.output("os", 0.0, "");
    let r = m.connect_port_out_element(c, "q", b, "os", 0);
    let want = "Type mismatch: Indexed outport connection requires vector source and scalar outport";
    assert_eq!(msg(r), want);
    assert!(matches!(
        m.add_input_port(c, "x", "ghost", "s", ""),
        Err(DynError::UnknownSystem(_))
    ));
    assert!(m.composite(c)?.in_ports()["p"].connections.is_empty());
    Ok(())
}

#[test]
fn in_links_check_the_shape_again_at_every_transfer() -> Result<(), DynError> {
    let mut m = Model::new();
    let c = m.insert_composite();
    let b = bare_with_inputs(&mut m)?;
    m.add_subsystem(c, b, "b")?;
    m.expand_single_input(c, "v", b, "v", PortValue::Vector(&[1.0, 2.0, 3.0]))?;
    m.set_mut(c, SetKind::Inputs)?.register_vector("v", 4, &[], "");
    assert_eq!(
        msg(m.copy_outputs(c)),
        "Dimension mismatch: Dimension mismatch in assignment"
    );
    m.set_mut(c, SetKind::Inputs)?.register_scalar("v", 1.0, "");
    assert_eq!(msg(m.copy_outputs(c)), "Type mismatch: Variable 'v' is a scalar");
    Ok(())
}

/// `outer ⊃ mid ⊃ inner ⊃ InOutTestSystem`, a vector carried in and out through every level.
fn three_levels(m: &mut Model) -> Result<(SystemId, SystemId), DynError> {
    let leaf = m.insert_leaf(LeafSystem::new(InOutTestSystem::build));
    let mut child = leaf;
    for _level in 0..3 {
        let comp = m.insert_composite();
        let sub = if child == leaf { "io" } else { "sub" };
        m.add_subsystem(comp, child, sub)?;
        let (input, output) = if child == leaf {
            ("input_vector", "input_output_vector")
        } else {
            ("vin", "vout")
        };
        m.expand_single_input(comp, "vin", child, input, PortValue::Vector(&[0.0; 3]))?;
        m.expand_single_output(comp, "vout", child, output, PortValue::Vector(&[]))?;
        child = comp;
    }
    Ok((child, leaf))
}

#[test]
fn nested_three_levels_deep_carry_ports_stores_and_revisions() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let (outer, leaf) = three_levels(m)?;
    m.store_recursively(outer, "vout")?;
    m.store(leaf, "input_output_vector")?;
    m.set_mut(outer, SetKind::Inputs)?.set_vector("vin", &[1.0, 2.0, 3.0])?;
    m.add_root(outer, Some("outer"))?;
    assert_eq!(m.path(leaf)?, "outer/sub/sub/io");
    assert_eq!(m.find("outer/sub/sub/io")?, leaf);
    let r0 = m.value_revision(outer)?;
    sim.simulate(0.2, 0.1, Solver::rk4())?;
    let m = sim.model();
    assert_ne!(m.value_revision(outer)?, r0, "the leaf's change shows at the top");
    assert_eq!(m.set(outer, SetKind::Outputs)?.get_vector("vout")?, &[1.0, 2.0, 3.0]);
    let mid = m.find("outer/sub")?;
    assert!(m.results(mid)?.contains("vout") && m.results(outer)?.contains("vout"));
    let stored = m.results(leaf)?.vector_series("input_output_vector")?;
    assert_eq!(&stored[stored.len() - 3..], &[1.0, 2.0, 3.0]);
    Ok(())
}

#[test]
fn parameters_forward_through_nested_composites() -> Result<(), DynError> {
    let mut m = Model::new();
    let leaf = m.insert_leaf(LeafSystem::new(ParameterTestSystem::build));
    let (inner, mid, outer) = (m.insert_composite(), m.insert_composite(), m.insert_composite());
    m.add_subsystem(inner, leaf, "p")?;
    m.add_subsystem(mid, inner, "inner")?;
    m.add_subsystem(outer, mid, "mid")?;
    m.add_par(inner, leaf, "parameter_vector")?;
    m.add_par(mid, inner, "parameter_vector")?;
    m.add_par(outer, mid, "parameter_vector")?;
    assert_eq!(m.parameter_owner(outer, "parameter_vector")?, leaf);
    let r0 = m.value_revision(outer)?;
    m.pars_mut(outer, "parameter_vector")?
        .set_vector("parameter_vector", &[7.0, 8.0])?;
    assert_eq!(
        m.pars(mid, "parameter_vector")?.get_vector("parameter_vector")?,
        &[7.0, 8.0]
    );
    assert_ne!(m.value_revision(outer)?, r0);
    let r1 = m.value_revision(outer)?;
    m.pars_mut(outer, "parameter_vector")?
        .set_vector("parameter_vector", &[7.0, 8.0])?;
    assert_eq!(m.value_revision(outer)?, r1, "an equal write leaves the revision");

    assert!(matches!(
        m.pars(outer, "parameter_map"),
        Err(DynError::UnknownParameter(_))
    ));
    let r = m.pars(outer, "parameter_vector")?.get_map("parameter_vector");
    assert!(matches!(r, Err(DynError::TypeMismatch(_))));
    m.add_par(outer, mid, "loop")?;
    m.add_par(mid, outer, "loop")?; // Swift recurses without end
    assert!(matches!(m.pars(outer, "loop"), Err(DynError::InvalidConfiguration(_))));
    let map: BTreeMap<String, f64> = [("a".to_string(), 1.0)].into();
    m.add_par(inner, leaf, "parameter_map")?;
    m.pars_mut(inner, "parameter_map")?
        .set_map("parameter_map", map.clone())?;
    assert_eq!(m.leaf(leaf)?.pars.get_map("parameter_map")?, &map);
    Ok(())
}
