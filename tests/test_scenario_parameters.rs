// Copyright (c) 2026 the Sarita project authors

//! Parameters as data: initial values and actions set scalar (a vector of one value),
//! vector-element and matrix-element parameters of an expression system (declared in the document and read by its
//! expressions) and of a native system type built through the registry; both runs equal hand-written Rust models
//! bit for bit. Parameter writes are restored by a scrub (keyframes hold parameters). Errors name their paths.

#![cfg(feature = "scenario")]

mod param_support;
mod scenario_support;

use param_support::{
    oscillator_leaf, oscillator_scenario, param_gain, param_gain_scenario, registry,
    run_hand_written,
};
use sarita_sim::VirtualTime;
use sarita_sim::hybrid::sarita_sim_dynamics::Registry;
use sarita_sim::scenario::{RunOutcome, ScenarioDocument, ScenarioRun};
use scenario_support::{run_to_end, same_bits};
use serde_json::{Value, json};

fn compare(run: &ScenarioRun, system: &str, stores: &[&str], times: &[f64], series: &[Vec<f64>]) {
    same_bits("time", run.series_times(system).expect("times"), times).unwrap();
    for (name, expected) in stores.iter().zip(series) {
        same_bits(name, run.series(system, name).expect("series"), expected).unwrap();
    }
}

#[test]
fn expression_system_parameters_equal_the_hand_written_model_bit_for_bit() {
    let doc = ScenarioDocument::from_json(&oscillator_scenario().to_string()).expect("document");
    let mut run = ScenarioRun::new(doc, &Registry::built_in()).expect("run");
    assert_eq!(run_to_end(&mut run, Some(37)), RunOutcome::Finished);
    let stores = ["x", "v", "y"];
    let (times, series) = run_hand_written(
        oscillator_leaf(),
        "osc",
        &stores,
        |pars| {
            let mut m = pars.get_matrix("M")?.to_vec();
            m[1][1] = 1.5;
            pars.set_matrix("M", &m)
        },
        &[(1_000_000, "TUNE")],
        3_000_000,
    );
    compare(&run, "osc", &stores, &times, &series);
    assert_eq!(times.len(), 301);
    // The writes matter: without them (no TUNE, no initial value) the run differs.
    let mut untouched = oscillator_scenario();
    untouched["events"] = json!([]);
    untouched["initial"] = json!([]);
    let doc = ScenarioDocument::from_json(&untouched.to_string()).expect("document");
    let mut other = ScenarioRun::new(doc, &Registry::built_in()).expect("run");
    assert_eq!(run_to_end(&mut other, None), RunOutcome::Finished);
    assert!(same_bits("x", other.series("osc", "x").expect("x"), &series[0]).is_err());
}

#[test]
fn registry_system_parameters_equal_the_hand_written_model_bit_for_bit() {
    let doc = ScenarioDocument::from_json(&param_gain_scenario().to_string()).expect("document");
    let mut run = ScenarioRun::new(doc, &registry()).expect("run");
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    let stores = ["z", "y"];
    let (times, series) = run_hand_written(
        param_gain().expect("leaf"),
        "g",
        &stores,
        |pars| {
            pars.set_vector("gain", &[3.0])?;
            let mut t = pars.get_matrix("table")?.to_vec();
            t[1][0] = 0.5;
            pars.set_matrix("table", &t)
        },
        &[(500_000, "OFFSET"), (1_000_000, "GAIN")],
        2_000_000,
    );
    compare(&run, "g", &stores, &times, &series);
    let mut untouched = param_gain_scenario();
    untouched["events"] = json!([]);
    let doc = ScenarioDocument::from_json(&untouched.to_string()).expect("document");
    let mut other = ScenarioRun::new(doc, &registry()).expect("run");
    assert_eq!(run_to_end(&mut other, None), RunOutcome::Finished);
    assert!(same_bits("z", other.series("g", "z").expect("z"), &series[0]).is_err());
}

#[test]
fn a_scrub_restores_parameters_written_after_the_keyframe() {
    let doc = ScenarioDocument::from_json(&oscillator_scenario().to_string()).expect("document");
    let mut run = ScenarioRun::new(doc, &Registry::built_in()).expect("run");
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    let first = run.series("osc", "x").expect("x").to_vec();
    let t = VirtualTime::from_micros(500_000).expect("t");
    while run.scrub(t, Some(100)).expect("scrub") == RunOutcome::Suspended {}
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    same_bits("x after scrub", run.series("osc", "x").expect("x"), &first).unwrap();
}

fn error_of(doc: &Value) -> (String, String) {
    let error = ScenarioDocument::from_json(&doc.to_string())
        .and_then(|d| ScenarioRun::new(d, &registry()).map(|_| ()))
        .expect_err("refused");
    (
        error.kind().to_string(),
        error.path().unwrap_or_default().to_string(),
    )
}

#[test]
fn parameter_errors_name_their_paths() {
    // A vector parameter without an element (it holds three values).
    let mut doc = param_gain_scenario();
    doc["initial"][0]["target"]["name"] = json!("offsets");
    assert_eq!(
        error_of(&doc),
        ("unknown_variable".into(), "initial[0].target".into())
    );
    // An element past the end of a matrix.
    let mut doc = param_gain_scenario();
    doc["initial"][1]["target"]["element"] = json!(4);
    assert_eq!(
        error_of(&doc),
        ("unknown_variable".into(), "initial[1].target".into())
    );
    // An unknown parameter in an action.
    let mut doc = param_gain_scenario();
    doc["on_event"]["GAIN"][0]["set"]["target"]["name"] = json!("nope");
    assert_eq!(
        error_of(&doc),
        (
            "unknown_variable".into(),
            "on_event.GAIN[0].set.target".into()
        )
    );
    // An expression system reading a parameter it does not declare.
    let mut doc = oscillator_scenario();
    doc["expression_systems"][0]["parameters"] = json!([{ "name": "k", "value": 4.0 }]);
    let (kind, path) = error_of(&doc);
    assert_eq!(kind, "unknown_variable");
    assert!(
        path.starts_with("expression_systems[0].states[1].rate"),
        "{path}"
    );
    // Two parameters of one name.
    let mut doc = oscillator_scenario();
    doc["expression_systems"][0]["parameters"][1]["name"] = json!("k");
    assert_eq!(
        error_of(&doc),
        (
            "duplicate_parameter".into(),
            "expression_systems[0].parameters[1]".into()
        )
    );
    // A string where a parameter value is expected.
    let mut doc = oscillator_scenario();
    doc["expression_systems"][0]["parameters"][0]["value"] = json!("four");
    assert_eq!(error_of(&doc).0, "parse");
}

#[test]
fn parameters_and_initial_values_round_trip() {
    for doc in [oscillator_scenario(), param_gain_scenario()] {
        let parsed = ScenarioDocument::from_json(&doc.to_string()).expect("document");
        assert_eq!(
            ScenarioDocument::from_json(&parsed.to_json()).expect("again"),
            parsed
        );
        assert!(!parsed.initial.is_empty());
    }
}
