// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Writing a configuration.

use serde_json::{Map, Number, Value};

use super::swift_display;
use crate::composite::PortDescriptor;
use crate::error::DynError;
use crate::model::{Model, SetKind, SystemId};
use crate::vars::VarKind;
use crate::wiring::kind_word;

/// Swift `validatedFinite`; integral values are written as JSON integers, as `JSONSerialization` writes them, and
/// everything else in the shortest form that reads back to the same `f64`.
fn number(v: f64, context: &str) -> Result<Value, DynError> {
    if !v.is_finite() {
        return Err(DynError::InvalidConfiguration(format!(
            "Cannot serialize non-finite value ({}) for '{context}'",
            swift_display(v)
        )));
    }
    let integral = v == v.trunc() && v.abs() < 9_007_199_254_740_992.0 && !(v == 0.0 && v.is_sign_negative());
    if integral {
        Ok(Value::from(v as i64))
    } else {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }
}

fn numbers(v: &[f64], context: &str) -> Result<Value, DynError> {
    v.iter()
        .map(|&x| number(x, context))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

fn rows(m: &[Vec<f64>], context: &str) -> Result<Value, DynError> {
    m.iter()
        .map(|r| numbers(r, context))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

fn name_of(m: &Model, id: SystemId) -> Result<String, DynError> {
    Ok(m.entry(id)?.name.clone())
}

fn ports(ports: &std::collections::BTreeMap<String, PortDescriptor>, input: bool) -> Result<Value, DynError> {
    let mut out = Map::new();
    for (name, d) in ports {
        let value = match d.kind {
            VarKind::Scalar => number(d.scalar_value.unwrap_or(0.0), name)?,
            VarKind::Vector => numbers(d.vector_value.as_deref().unwrap_or(&[]), name)?,
            VarKind::Matrix => rows(d.matrix_value.as_deref().unwrap_or(&[]), name)?,
        };
        let key = if input { "input" } else { "output" };
        let conns: Vec<Value> = d
            .connections
            .iter()
            .map(|t| {
                let mut c = Map::new();
                c.insert("subsystem".into(), Value::from(t.subsystem.as_str()));
                c.insert(key.into(), Value::from(t.target.as_str()));
                Value::Object(c)
            })
            .collect();
        let mut p = Map::new();
        p.insert("type".into(), Value::from(kind_word(d.kind)));
        p.insert("description".into(), Value::from(d.description.as_str()));
        p.insert("value".into(), value);
        p.insert("connections".into(), Value::Array(conns));
        out.insert(name.clone(), Value::Object(p));
    }
    Ok(Value::Object(out))
}

/// Swift `serializeSystem`: `siblings` are the systems a connection may name (the top level, or the composite's
/// children).
fn system(m: &Model, id: SystemId, siblings: &[SystemId]) -> Result<Value, DynError> {
    let mut d = Map::new();
    d.insert("type".into(), Value::from(m.type_name(id)?));
    d.insert("module".into(), Value::from(m.module_name(id)?));
    let stores: Vec<Value> = m
        .results(id)?
        .stores()
        .iter()
        .map(|s| Value::from(s.as_str()))
        .collect();
    d.insert("stores".into(), Value::Array(stores));

    let mut conns = Vec::new();
    for c in m.connections(id)? {
        let output = m.set(id, c.source_set)?.name(c.source).to_string();
        let input = m.set(c.target, SetKind::Inputs)?.name(c.target_input).to_string();
        if !siblings.contains(&c.target) {
            // Swift drops such a connection silently.
            return Err(DynError::InvalidConfiguration(format!(
                "Cannot save connection '{output}' -> '{input}' of '{}': its target is not a sibling",
                m.path(id)?
            )));
        }
        let mut row = vec![
            Value::from(output),
            Value::from(name_of(m, c.target)?),
            Value::from(input),
        ];
        if let Some(e) = c.element {
            row.push(Value::from(e));
        }
        conns.push(Value::Array(row));
    }
    d.insert("connections".into(), Value::Array(conns));

    let set = m.set(id, SetKind::Inputs)?;
    let mut inputs = Map::new();
    for name in set.scalar_names() {
        inputs.insert(name.to_string(), number(set.get_scalar(name)?, name)?);
    }
    for name in set.vector_names() {
        inputs.insert(name.to_string(), numbers(set.get_vector(name)?, name)?);
    }
    for name in set.matrix_names() {
        inputs.insert(name.to_string(), rows(&set.matrix_rows(name)?, name)?);
    }
    d.insert("inputs".into(), Value::Object(inputs));

    if let Ok(comp) = m.composite(id) {
        d.insert("in_ports".into(), ports(comp.in_ports(), true)?);
        d.insert("out_ports".into(), ports(comp.out_ports(), false)?);
        let children = comp.children();
        let mut subs = Map::new();
        for &child in children {
            subs.insert(name_of(m, child)?, system(m, child, children)?);
        }
        d.insert("subsystems".into(), Value::Object(subs));
    }
    Ok(Value::Object(d))
}

/// Swift `saveConfig(to:)`'s document: `{"systems": {name: system}}` over the top level in registration order.
pub(crate) fn model_config(m: &Model) -> Result<Value, DynError> {
    let mut systems = Map::new();
    let roots = m.roots();
    for &id in roots {
        systems.insert(name_of(m, id)?, system(m, id, roots)?);
    }
    let mut top = Map::new();
    top.insert("systems".into(), Value::Object(systems));
    Ok(Value::Object(top))
}
