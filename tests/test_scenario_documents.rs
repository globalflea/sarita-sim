// Copyright (c) 2026 the Sarita project authors

//! Scenario and monitor documents: JSON round trip (bit-exact numbers), and typed errors that name the JSON path
//! at fault, from the reader (`Parse`), from validation without a model and from building against the model
//! (`Invalid` with a `kind`).

#![cfg(feature = "scenario")]

mod scenario_support;

use sarita_sim::scenario::{MonitorDocument, ScenarioDocument, ScenarioError, ScenarioRun};
use scenario_support::{ball_scenario, networked_pid_scenario, var};
use serde_json::{Value, json};

fn ball() -> Value {
    ball_scenario(
        json!({ "until_us": 1000000, "sample_interval_us": 10000, "keyframe_interval_us": 250000 }),
        true,
    )
}

/// Builds `doc` and returns the error's path and kind.
fn refused(doc: &Value) -> (String, String) {
    match ScenarioRun::from_json(&doc.to_string()) {
        Ok(_) => panic!("accepted: {doc}"),
        Err(e) => (e.path().unwrap_or("").to_string(), e.kind().to_string()),
    }
}

#[test]
fn documents_round_trip_bit_for_bit() {
    for doc in [ball(), networked_pid_scenario()] {
        let parsed = ScenarioDocument::from_json(&doc.to_string()).expect("parse");
        let text = parsed.to_json();
        let again = ScenarioDocument::from_json(&text).expect("re-parse");
        assert_eq!(parsed, again);
        assert_eq!(text, again.to_json(), "writing is stable");
    }
    // Hex bit patterns read exactly and come back as numbers (finite) or hex (not finite).
    let mut doc = ball();
    doc["expression_systems"][0]["states"][1]["rate"] = json!({ "const": "c0239eb851eb851f" });
    doc["on_state_event"][0]["watch"]["below"] = json!("fff0000000000000");
    let parsed = ScenarioDocument::from_json(&doc.to_string()).expect("hex");
    let text = parsed.to_json();
    assert!(text.contains(r#"{"const":-9.81}"#), "{text}");
    assert!(text.contains(r#""below":"fff0000000000000""#), "{text}");
    assert_eq!(ScenarioDocument::from_json(&text).expect("again"), parsed);
    let monitor = MonitorDocument::from_json(
        r#"{"schema":1,"name":"m","signals":[{"name":"h","value":{"var":{"system":"ball","name":"y"}}}],
            "invariants":[{"kind":"at_most","name":"h ≤ 0.5","value":{"signal":"h"},"limit":"3fe0000000000000"}]}"#,
    )
    .expect("monitor");
    assert_eq!(
        MonitorDocument::from_json(&monitor.to_json()).expect("again"),
        monitor
    );
}

#[test]
fn parse_errors_name_the_json_path_line_and_column() {
    let mut doc = ball();
    doc["run"]["until_us"] = json!("soon");
    match ScenarioDocument::from_json(&doc.to_string()) {
        Err(ScenarioError::Parse {
            path, line, column, ..
        }) => {
            assert_eq!(path, "run.until_us");
            assert!(line == 1 && column > 0);
        }
        other => panic!("{other:?}"),
    }
    let mut doc = ball();
    doc["on_event"]["KICK"][0]["set"]["value"]["add"][1] = json!({ "pow": 2 });
    match ScenarioDocument::from_json(&doc.to_string()) {
        Err(ScenarioError::Parse { path, .. }) => {
            assert!(path.starts_with("on_event.KICK[0].set.value"), "{path}")
        }
        other => panic!("{other:?}"),
    }
    let mut doc = ball();
    doc["run"]["speed"] = json!(2);
    assert!(
        matches!(ScenarioDocument::from_json(&doc.to_string()), Err(ScenarioError::Parse { path, .. }) if path == "run.speed")
    );
    assert!(matches!(
        ScenarioDocument::from_json("{\"schema\": 1"),
        Err(ScenarioError::Parse { .. })
    ));
}

#[test]
fn validation_errors_name_the_path_and_kind() {
    type Edit = fn(&mut Value);
    let cases: [(Edit, &str, &str); 10] = [
        (|d| d["schema"] = json!(2), "schema", "unsupported_schema"),
        (
            |d| d["run"]["sample_interval_us"] = json!(0),
            "run.sample_interval_us",
            "invalid_interval",
        ),
        (
            |d| d["on_event"]["KICK"][1]["schedule"]["delay_s"] = json!({ "const": 1.0 }),
            "on_event.KICK[1].schedule",
            "conflicting_delay",
        ),
        (
            |d| d["on_event"]["KICK"][0]["set"]["value"] = json!({ "signal": "h" }),
            "on_event.KICK[0].set.value",
            "term_not_allowed",
        ),
        (
            |d| d["on_event"]["KICK"][0]["set"]["target"] = json!({ "name": "v" }),
            "on_event.KICK[0].set.target",
            "missing_system",
        ),
        (
            |d| d["on_event"]["STATE_EVENT"] = json!([]),
            "on_event.STATE_EVENT",
            "reserved_tag",
        ),
        (
            |d| d["on_state_event"][0]["watch"]["above"] = json!(1.0),
            "on_state_event[0].watch",
            "watch_level",
        ),
        (
            |d| {
                let r = d["on_state_event"][0].clone();
                if let Some(rules) = d["on_state_event"].as_array_mut() {
                    rules.push(r);
                }
            },
            "on_state_event[1].watch",
            "duplicate_watch",
        ),
        (
            |d| d["on_discrete_step"] = json!([{ "set": { "target": { "system": "ball", "name": "v" }, "value": "event_number" } }]),
            "on_discrete_step[0].set.value",
            "term_not_allowed",
        ),
        (
            |d| d["expression_systems"][0]["states"][0]["rate"] = var("ball", "v"),
            "expression_systems[0].states[0].rate",
            "term_not_allowed",
        ),
    ];
    for (edit, path, kind) in cases {
        let mut doc = ball();
        edit(&mut doc);
        assert_eq!(refused(&doc), (path.to_string(), kind.to_string()), "{doc}");
    }
    let mut doc = ball();
    doc["events"][0]["values"] = json!([1.0]);
    doc["events"][0]["description"] = json!("x");
    assert_eq!(
        refused(&doc),
        (
            "events[0]".to_string(),
            "values_and_description".to_string()
        )
    );
}

#[test]
fn names_are_checked_against_the_built_model() {
    type Edit = fn(&mut Value);
    let cases: [(Edit, &str, &str); 6] = [
        (
            |d| d["on_event"]["KICK"][0]["set"]["target"]["system"] = json!("bal"),
            "on_event.KICK[0].set.target",
            "unknown_system",
        ),
        (
            |d| d["on_event"]["KICK"][0]["set"]["value"]["add"][0] = var("ball", "w"),
            "on_event.KICK[0].set.value.add[0]",
            "unknown_variable",
        ),
        (
            |d| d["on_state_event"][0]["watch"]["variable"] = json!("z"),
            "on_state_event[0].watch.variable",
            "unknown_variable",
        ),
        (
            |d| d["expression_systems"][0]["states"][0]["rate"] = json!({ "var": { "name": "q" } }),
            "expression_systems[0].states[0].rate",
            "unknown_variable",
        ),
        (
            |d| d["expression_systems"][0]["stores"] = json!(["y", "nope"]),
            "expression_systems[0].stores[1]",
            "unknown_variable",
        ),
        (
            |d| d["model"] = json!({ "systems": { "x": { "type": "NoSuchSystem" } } }),
            "model",
            "model",
        ),
    ];
    for (edit, path, kind) in cases {
        let mut doc = ball();
        edit(&mut doc);
        assert_eq!(refused(&doc), (path.to_string(), kind.to_string()), "{doc}");
    }
    let mut doc = ball();
    doc["monitors"] = json!([{ "schema": 1, "name": "m", "signals": [{ "name": "h", "value": var("ball", "height") }],
        "formulas": [{ "name": "f", "formula": { "op": "always", "f": { "op": "atom",
            "atom": { "kind": "at_most", "name": "low", "value": { "signal": "h" }, "limit": 2.0 } } } }] }]);
    assert_eq!(
        refused(&doc),
        (
            "monitors[0].formulas[0].formula".to_string(),
            "unbounded_formula".to_string()
        )
    );
    doc["monitors"][0]["formulas"][0]["formula"]["op"] = json!("next");
    doc["monitors"][0]["signals"][0]["value"] = var("ball", "heigth");
    assert_eq!(
        refused(&doc),
        (
            "monitors[0].signals[0].value".to_string(),
            "unknown_variable".to_string()
        )
    );
}
