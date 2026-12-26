// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Reading a configuration. Each `as_*` helper is one of Swift's `as?` casts: a value of another JSON
//! type is `None`, and the caller does what Swift does with `nil` (skip, default, or throw). Systems and subsystems
//! are built in sorted name order, connections after all siblings exist.

use serde_json::{Map, Value};

use super::strict_f64;
use crate::error::DynError;
use crate::model::{Model, SetKind, SystemId};
use crate::registry::{MadeSystem, Registry};

type Object = Map<String, Value>;

fn invalid(msg: String) -> DynError {
    DynError::InvalidConfiguration(msg)
}

/// Swift `as? [String: [String: Any]]`: an object whose values are all objects.
fn as_object_of_objects(v: Option<&Value>) -> Option<Vec<(&String, &Object)>> {
    let obj = v?.as_object()?;
    obj.iter().map(|(k, x)| x.as_object().map(|o| (k, o))).collect()
}

/// Swift `as? [String]`.
fn as_strings(v: Option<&Value>) -> Option<Vec<&str>> {
    v?.as_array()?.iter().map(Value::as_str).collect()
}

/// Swift `as? [[Any]]`: an array whose elements are all arrays.
fn as_rows(v: Option<&Value>) -> Option<Vec<&Vec<Value>>> {
    v?.as_array()?.iter().map(Value::as_array).collect()
}

/// Swift `compactMap { asStrictDouble($0) }`.
fn compact(v: &[Value]) -> Vec<f64> {
    v.iter().filter_map(strict_f64).collect()
}

/// Swift `(x as? NSNumber)?.intValue`: integers as they are, reals truncated toward zero, booleans 0 / 1.
fn ns_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        _ => None,
    }
}

/// Swift `applyConnections`: rows `[output, target, input]` or `[output, target, input, element]`.
fn apply_connections(
    m: &mut Model,
    rows: &[&Vec<Value>],
    source: SystemId,
    parent: Option<SystemId>,
) -> Result<(), DynError> {
    for row in rows {
        let strs = (row.first().and_then(Value::as_str), row.get(1).and_then(Value::as_str));
        let (Some(out), Some(target), Some(input)) = (strs.0, strs.1, row.get(2).and_then(Value::as_str)) else {
            return Err(invalid("Invalid connection entry in configuration".into()));
        };
        let target = match parent {
            Some(p) => m.child_by_name(p, target).ok(),
            None => m.root_by_name(target),
        }
        .ok_or_else(|| invalid("Invalid connection entry in configuration".into()))?;
        match row.get(3).and_then(ns_int) {
            Some(element) => m.connect_element(source, out, target, input, element)?,
            None => m.connect(source, out, target, input)?,
        }
    }
    Ok(())
}

/// Swift `restoreCompositePorts`, in-ports then out-ports, each in sorted name order.
fn restore_ports(m: &mut Model, comp: SystemId, dict: &Object) -> Result<(), DynError> {
    for input in [true, false] {
        let key = if input { "in_ports" } else { "out_ports" };
        let Some(ports) = as_object_of_objects(dict.get(key)) else {
            continue;
        };
        for (name, p) in ports {
            let kind = p.get("type").and_then(Value::as_str).unwrap_or("scalar");
            let desc = p.get("description").and_then(Value::as_str).unwrap_or("");
            let value = p.get("value");
            match kind {
                "scalar" => {
                    if let Some(v) = value.and_then(strict_f64) {
                        if input {
                            m.add_port_in(comp, name, v, desc)?;
                        } else {
                            m.add_port_out(comp, name, v, desc)?;
                        }
                    }
                }
                "vector" => {
                    if let Some(v) = value.and_then(Value::as_array) {
                        if input {
                            m.add_port_in_vector(comp, name, &compact(v), desc)?;
                        } else {
                            m.add_port_out_vector(comp, name, &compact(v), desc)?;
                        }
                    }
                }
                "matrix" => {
                    if let Some(r) = as_rows(value) {
                        let rows: Vec<Vec<f64>> = r.iter().map(|row| compact(row)).collect();
                        if input {
                            m.add_port_in_matrix(comp, name, &rows, desc)?;
                        } else {
                            m.add_port_out_matrix(comp, name, &rows, desc)?;
                        }
                    }
                }
                _ => {} // Swift creates no port for another kind word; links to it then fail
            }
            // Swift `as? [[String: String]]`: objects whose values are all strings, else no links.
            let links: Vec<&Object> = p
                .get("connections")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().map(Value::as_object).collect::<Option<Vec<_>>>())
                .filter(|a| a.iter().all(|o| o.values().all(Value::is_string)))
                .unwrap_or_default();
            let target_key = if input { "input" } else { "output" };
            for c in links {
                let sub = c.get("subsystem").and_then(Value::as_str);
                let target = c.get(target_key).and_then(Value::as_str);
                let child = sub.and_then(|s| m.child_by_name(comp, s).ok());
                let (Some(child), Some(target)) = (child, target) else {
                    let dir = if input { "in_port" } else { "out_port" };
                    return Err(invalid(format!("Invalid composite {dir} connection on '{name}'")));
                };
                if input {
                    m.connect_port_in(comp, name, child, target)?;
                } else {
                    m.connect_port_out(comp, name, child, target)?;
                }
            }
        }
    }
    Ok(())
}

/// Swift's input rule: a number is a scalar, an array of numbers a vector, an array of arrays of numbers a matrix,
/// anything else (a boolean, a string, a mixed array) is an error.
fn set_input(m: &mut Model, id: SystemId, name: &str, v: &Value) -> Result<(), DynError> {
    let set = m.set_mut(id, SetKind::Inputs)?;
    if let Some(d) = strict_f64(v) {
        return set.set_scalar(name, d);
    }
    if let Some(a) = v.as_array().filter(|a| a.iter().all(|x| strict_f64(x).is_some())) {
        return set.set_vector(name, &compact(a));
    }
    if let Some(r) = as_rows(Some(v)).filter(|r| r.iter().all(|row| row.iter().all(|x| strict_f64(x).is_some()))) {
        let rows: Vec<Vec<f64>> = r.iter().map(|row| compact(row)).collect();
        return set.set_matrix_rows(name, &rows);
    }
    Err(invalid(format!("Invalid input value for '{name}'")))
}

/// Swift `deserializeSystem`: the system, then (composites) its subsystems, their connections and the ports, then
/// inputs and stores. Returns the system and its own connection rows, applied by the caller.
fn system<'a>(
    m: &mut Model,
    dict: &'a Object,
    registry: &Registry,
) -> Result<(SystemId, Vec<&'a Vec<Value>>), DynError> {
    let (Some(type_name), Some(module)) = (
        dict.get("type").and_then(Value::as_str),
        dict.get("module").and_then(Value::as_str),
    ) else {
        return Err(invalid("System entry missing 'type' or 'module'".into()));
    };
    let id = match registry.make_system(module, type_name)? {
        MadeSystem::Leaf(leaf) => m.insert_leaf(*leaf),
        MadeSystem::Composite => m.insert_composite(),
    };
    if m.composite(id).is_ok() {
        if let Some(mut subs) = as_object_of_objects(dict.get("subsystems")) {
            subs.sort_by(|a, b| a.0.cmp(b.0));
            let mut pending = Vec::new();
            for (name, sub_dict) in subs {
                let (sub, rows) = system(m, sub_dict, registry)?;
                m.add_subsystem(id, sub, name)?;
                pending.push((sub, rows));
            }
            for (sub, rows) in pending {
                apply_connections(m, &rows, sub, Some(id))?;
            }
        }
        restore_ports(m, id, dict)?;
    }
    if let Some(inputs) = dict.get("inputs").and_then(Value::as_object) {
        for (name, v) in inputs {
            set_input(m, id, name, v)?;
        }
    }
    for name in as_strings(dict.get("stores")).unwrap_or_default() {
        m.store(id, name)?;
    }
    Ok((id, as_rows(dict.get("connections")).unwrap_or_default()))
}

/// Swift `loadConfig(from:registry:)` after reading the file: a new model, systems in sorted name order.
pub(crate) fn model_from(raw: &Value, source: &str, registry: &Registry) -> Result<Model, DynError> {
    let Some(mut systems) = as_object_of_objects(raw.as_object().and_then(|o| o.get("systems"))) else {
        return Err(invalid(format!("Missing top-level 'systems' dictionary in {source}")));
    };
    systems.sort_by(|a, b| a.0.cmp(b.0));
    let mut m = Model::new();
    let mut pending = Vec::new();
    for (name, dict) in systems {
        let (id, rows) = system(&mut m, dict, registry)?;
        m.add_root(id, Some(name))?;
        pending.push((id, rows));
    }
    for (id, rows) in pending {
        apply_connections(&mut m, &rows, id, None)?;
    }
    Ok(m)
}
