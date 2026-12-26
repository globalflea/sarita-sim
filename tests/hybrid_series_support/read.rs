// Copyright (c) 2026 the Sarita project authors

//! Reading `dynamics/tests/fixtures/hybrid_series.json` for `parity_hybrid_series.rs`: the fixture, its pinned case
//! names, the hex and integer readers, the bit-for-bit comparisons and the run request of a case.

use sarita_sim::VirtualTime;
use sarita_sim::hybrid::HybridRunRequest;
use sarita_sim::hybrid::sarita_sim_dynamics::{Solver, SolverKind};
use serde_json::Value;

pub const FIXTURE: &str = include_str!("../../dynamics/tests/fixtures/hybrid_series.json");

pub const CASES: [&str; 6] = [
    "falling_ball",
    "falling_ball",
    "falling_ball",
    "pid_events",
    "keyframe_uninterrupted",
    "keyframe_continued",
];

pub type Res<T> = Result<T, String>;

pub fn hex(v: &Value) -> Res<f64> {
    let s = v
        .as_str()
        .ok_or_else(|| format!("{v} is not a hex string"))?;
    if s.len() != 16 {
        return Err(format!("'{s}' is not 16 hex digits"));
    }
    u64::from_str_radix(s, 16)
        .map(f64::from_bits)
        .map_err(|e| format!("'{s}': {e}"))
}

pub fn field<'a>(case: &'a Value, key: &str) -> Res<&'a Value> {
    case.get(key).ok_or_else(|| format!("missing '{key}'"))
}

pub fn int(v: &Value) -> Res<i64> {
    v.as_i64().ok_or_else(|| format!("{v} is not an integer"))
}

pub fn time_us(case: &Value, key: &str) -> Res<VirtualTime> {
    let us = u64::try_from(int(field(case, key)?)?).map_err(|e| e.to_string())?;
    VirtualTime::from_micros(us).map_err(|e| e.to_string())
}

pub fn doubles(v: &Value) -> Res<Vec<f64>> {
    v.as_array()
        .ok_or_else(|| format!("{v} is not an array"))?
        .iter()
        .map(hex)
        .collect()
}

pub fn same_bits(what: &str, rust: &[f64], swift: &[f64]) -> Res<()> {
    if rust.len() != swift.len() {
        return Err(format!(
            "{what}: {} values, Swift {}",
            rust.len(),
            swift.len()
        ));
    }
    match rust
        .iter()
        .zip(swift)
        .position(|(a, b)| a.to_bits() != b.to_bits())
    {
        Some(i) => Err(format!(
            "{what}[{i}]: Rust {:e} ({:016x}), Swift {:e} ({:016x})",
            rust[i],
            rust[i].to_bits(),
            swift[i],
            swift[i].to_bits()
        )),
        None => Ok(()),
    }
}

pub fn same<T: PartialEq + std::fmt::Debug>(what: &str, rust: &T, swift: &T) -> Res<()> {
    if rust == swift {
        Ok(())
    } else {
        Err(format!("{what}: Rust {rust:?}, Swift {swift:?}"))
    }
}

pub fn solver_of(case: &Value) -> Res<Solver> {
    let s = field(case, "solver")?;
    let kind: SolverKind = field(s, "kind")?
        .as_str()
        .unwrap_or_default()
        .parse()
        .map_err(|e| format!("{e}"))?;
    let dense = field(s, "dense_output")?
        .as_bool()
        .ok_or("dense_output is not a bool")?;
    Ok(Solver::new(kind)
        .with_tolerances(
            hex(field(s, "absolute_error")?)?,
            hex(field(s, "relative_error")?)?,
        )
        .with_dense_output(dense))
}

pub fn request_of(case: &Value) -> Res<HybridRunRequest> {
    let mut request = HybridRunRequest::new(
        time_us(case, "until_us")?,
        time_us(case, "sample_interval_us")?,
    )
    .with_solver(solver_of(case)?);
    if !field(case, "keyframe_interval_us")?.is_null() {
        request = request.with_keyframes(time_us(case, "keyframe_interval_us")?);
    }
    Ok(request)
}

pub fn cases() -> Res<Vec<Value>> {
    let doc: Value = serde_json::from_str(FIXTURE).map_err(|e| e.to_string())?;
    let header = field(&doc, "header")?;
    same(
        "family",
        &field(header, "family")?.as_str(),
        &Some("hybrid_series"),
    )?;
    let cases = field(&doc, "cases")?.as_array().ok_or("cases")?.clone();
    let names: Vec<&str> = cases
        .iter()
        .map(|c| c.get("name").and_then(Value::as_str).unwrap_or("?"))
        .collect();
    same("case names", &names, &CASES.to_vec())?;
    Ok(cases)
}

pub fn label(i: usize, case: &Value) -> String {
    let name = case.get("name").and_then(Value::as_str).unwrap_or("?");
    let solver = solver_of(case)
        .map(|s| s.name().to_string())
        .unwrap_or_default();
    format!("case {i} {name} {solver}")
}
