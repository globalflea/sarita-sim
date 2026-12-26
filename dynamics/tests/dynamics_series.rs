// Copyright (c) 2026 the Sarita project authors

//! Replays `tests/fixtures/dynamics_series.json` (family `dynamics_series`,
//! recorded with Swift): every library system alone in a simulation, default
//! inputs, `storeAll()` before `addSystem`, `simulate(duration: 10, dt: 0.1, solver:)` once per solver. Every stored
//! time and every stored sample is compared bit for bit, with the stored names in Swift's order and the final time.
//!
//! | Cases | Rule | Reason |
//! | :- | :- | :- |
//! | every case (64) | bit-exact | the run loop, integrators and models follow Swift's operation order |
//!
//! No case is skipped; an unknown class counts as skipped and
//! fails the test, and so does any case count other than 64 (a removed case, an empty list).

use sarita_sim_dynamics::library::{
    Adder, Adder3D, Adder6D, DiscretePID, LogisticMap, MassSpringDamper, PredatorPrey, PyMassSpringDamper,
    ReadTextInput, RigidBody, ScalarAdder, SquareWave, VanDerPol, py_van_der_pol, python_adder, python_adder3d,
};
use sarita_sim_dynamics::{LeafSystem, Simulation, Solver, SolverKind};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/dynamics_series.json");

/// The library system Swift's exporter names `class`, or `None` for a class this crate does not have.
fn build(class: &str) -> Option<LeafSystem> {
    Some(match class {
        "VanDerPol" => LeafSystem::new(VanDerPol::build),
        "PyVanDerPol" => LeafSystem::new(py_van_der_pol),
        "MassSpringDamper" => LeafSystem::new(MassSpringDamper::build),
        "PyMassSpringDamper" => LeafSystem::new(PyMassSpringDamper::build),
        "PredatorPrey" => LeafSystem::new(PredatorPrey::build),
        "SquareWave" => LeafSystem::new(SquareWave::build),
        "Adder" => LeafSystem::new(Adder::build),
        "PythonAdder" => LeafSystem::new(python_adder),
        "Adder3D" => LeafSystem::new(Adder3D::build),
        "PythonAdder3D" => LeafSystem::new(python_adder3d),
        "Adder6D" => LeafSystem::new(Adder6D::build),
        "ScalarAdder" => LeafSystem::new(ScalarAdder::build),
        "LogisticMap" => LeafSystem::new(LogisticMap::build),
        "DiscretePID" => LeafSystem::new(DiscretePID::build),
        "RigidBody" => LeafSystem::new(RigidBody::build),
        "ReadTextInput" => LeafSystem::new(ReadTextInput::build),
        _ => return None,
    })
}

fn hex(v: &Value) -> Result<f64, String> {
    let s = v.as_str().ok_or_else(|| format!("{v} is not a hex string"))?;
    u64::from_str_radix(s, 16)
        .map(f64::from_bits)
        .map_err(|e| format!("'{s}': {e}"))
}

fn field<'a>(case: &'a Value, key: &str) -> Result<&'a Value, String> {
    case.get(key).ok_or_else(|| format!("missing '{key}'"))
}

/// A stored series flattened sample-major (`[t]`, `[t][i]`, `[t][r][c]` → one list), with its nesting depth.
fn flatten(v: &Value, out: &mut Vec<f64>) -> Result<usize, String> {
    match v {
        Value::Array(items) => {
            let mut depth = 1;
            for item in items {
                depth = 1 + flatten(item, out)?;
            }
            Ok(depth)
        }
        other => {
            out.push(hex(other)?);
            Ok(0)
        }
    }
}

fn same_bits(what: &str, rust: &[f64], swift: &[f64]) -> Result<(), String> {
    if rust.len() != swift.len() {
        return Err(format!("{what}: {} samples, Swift {}", rust.len(), swift.len()));
    }
    match rust.iter().zip(swift).position(|(a, b)| a.to_bits() != b.to_bits()) {
        Some(i) => Err(format!("{what}[{i}]: Rust {:e}, Swift {:e}", rust[i], swift[i])),
        None => Ok(()),
    }
}

fn solver_of(case: &Value) -> Result<Solver, String> {
    let s = field(case, "solver")?;
    let kind: SolverKind = field(s, "kind")?
        .as_str()
        .unwrap_or_default()
        .parse()
        .map_err(|e| format!("{e}"))?;
    let dense = field(s, "dense_output")?.as_bool().unwrap_or(false);
    Ok(Solver::new(kind)
        .with_tolerances(hex(field(s, "absolute_error")?)?, hex(field(s, "relative_error")?)?)
        .with_dense_output(dense))
}

/// Rebuilds and runs one case; `Ok(false)` when the system is not ported yet.
fn replay(case: &Value) -> Result<bool, String> {
    let class = field(case, "class")?.as_str().unwrap_or_default();
    let Some(leaf) = build(class) else { return Ok(false) };
    let solver = solver_of(case)?;
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let id = m.insert_leaf(leaf);
    m.store_all(id).map_err(|e| e.to_string())?;
    m.add_root(id, None).map_err(|e| e.to_string())?;
    let type_name = m.type_name(id).map_err(|e| e.to_string())?;
    if Some(type_name) != field(case, "system_type_name")?.as_str() {
        return Err(format!("type name {type_name}"));
    }
    let run = sim.simulate(hex(field(case, "duration")?)?, hex(field(case, "dt")?)?, solver);
    if let Some(e) = case.get("error") {
        return if run.is_err() {
            Ok(true)
        } else {
            Err(format!("Swift threw {e}, Rust ran"))
        };
    }
    run.map_err(|e| e.to_string())?;
    let store = sim.model().results(id).map_err(|e| e.to_string())?;
    let mut swift = Vec::new();
    flatten(field(case, "time")?, &mut swift)?;
    same_bits("time", store.times(), &swift)?;
    let order: Vec<&str> = store.store_names().chain(store.store_matrix_names()).collect();
    let swift_order: Vec<&str> = field(case, "variable_order")?
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if order != swift_order {
        return Err(format!("stored names {order:?}, Swift {swift_order:?}"));
    }
    let vars = field(case, "variables")?;
    for name in order {
        let mut swift = Vec::new();
        let depth = flatten(field(vars, name)?, &mut swift)?;
        let rust = match depth {
            1 => store.series(name),
            2 => store.vector_series(name),
            _ => store.matrix_series(name),
        };
        same_bits(name, rust.map_err(|e| e.to_string())?, &swift)?;
    }
    let final_time = hex(field(case, "final_time")?)?;
    same_bits("final_time", &[sim.time()], &[final_time])?;
    Ok(true)
}

/// The number of cases Swift's exporter recorded: 16 library systems x 4 solver set-ups.
const CASES: usize = 64;

/// Replays every case of `doc`: `Ok` only if there are exactly [`CASES`], none skipped and all match.
fn check_series(doc: &Value) -> Result<(), String> {
    let cases = doc.get("cases").and_then(Value::as_array).ok_or("no cases")?;
    if cases.len() != CASES {
        return Err(format!("{} cases, expected {CASES}", cases.len()));
    }
    let (mut compared, mut skipped, mut failures) = (0, Vec::new(), Vec::new());
    for (i, case) in cases.iter().enumerate() {
        let class = case.get("class").and_then(Value::as_str).unwrap_or("?");
        let solver = solver_of(case).map(|s| format!("{} dense={}", s.name(), s.dense_output));
        let label = format!("case {i} {class} {}", solver.unwrap_or_default());
        match replay(case) {
            Ok(true) => compared += 1,
            Ok(false) => skipped.push(label),
            Err(e) => failures.push(format!("{label}: {e}")),
        }
    }
    println!(
        "dynamics_series: {compared} cases match bit for bit; {} skipped:",
        skipped.len()
    );
    for s in &skipped {
        println!("  skipped {s}");
    }
    if !skipped.is_empty() {
        return Err(format!("skipped {skipped:?}: every library system is ported"));
    }
    if failures.is_empty() && compared == CASES {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

#[test]
fn every_swift_recorded_series_matches_bit_for_bit() -> Result<(), String> {
    let doc: Value = serde_json::from_str(FIXTURE).map_err(|e| e.to_string())?;
    check_series(&doc)
}

#[test]
fn a_removed_or_unknown_case_fails() -> Result<(), String> {
    let doc: Value = serde_json::from_str(FIXTURE).map_err(|e| e.to_string())?;
    let mut fewer = doc.clone();
    fewer
        .get_mut("cases")
        .and_then(Value::as_array_mut)
        .ok_or("cases")?
        .pop();
    assert!(check_series(&fewer).is_err(), "a fixture with a case removed passes");
    let mut unknown = doc.clone();
    *unknown.pointer_mut("/cases/0/class").ok_or("class")? = Value::String("NoSuchSystem".into());
    assert!(check_series(&unknown).is_err(), "an unknown class passes as skipped");
    let mut empty = doc;
    *empty.pointer_mut("/cases").ok_or("cases")? = Value::Array(Vec::new());
    assert!(check_series(&empty).is_err(), "an empty fixture passes");
    Ok(())
}

#[test]
fn a_one_ulp_change_in_any_recorded_value_is_detected() -> Result<(), String> {
    let doc: Value = serde_json::from_str(FIXTURE).map_err(|e| e.to_string())?;
    let cases = doc.get("cases").and_then(Value::as_array).ok_or("no cases")?;
    // DiscretePID dp5 dense (a discrete system) and VanDerPol ck54 (adaptive): a sample, a time, the final time.
    for (i, path) in [
        (58, "/variables/outsig/7"),
        (1, "/variables/x/5"),
        (1, "/time/3"),
        (58, "/final_time"),
    ] {
        let mut case = cases.get(i).cloned().ok_or("case")?;
        assert!(replay(&case)?, "case {i} replays");
        let v = case.pointer_mut(path).ok_or(path)?;
        let bits = u64::from_str_radix(v.as_str().unwrap_or_default(), 16).map_err(|e| e.to_string())?;
        *v = Value::String(format!("{:016x}", bits ^ 1));
        assert!(
            replay(&case).is_err(),
            "case {i}: a one-ulp change at {path} is detected"
        );
    }
    Ok(())
}
