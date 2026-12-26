// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim's own tests, pysim/tests/ (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from Python to Swift, and from Swift to Rust; run by event handlers and scenario documents too.

//! Scenario documents of the parity tests (the hand-written models of `tests/parity_hybrid/` and
//! `tests/hybrid_support/` written as data) and what a run recorded, for bit-for-bit comparison.

#![allow(dead_code)]

pub mod gate6;

use sarita_sim::scenario::{ObservedPoint, RunOutcome, ScenarioRun};
use serde_json::{Value, json};

pub const CPP: &str = "pysim.systems.defaultsystemcollection1";

/// `{"var": {"system": s, "name": n}}`.
pub fn var(system: &str, name: &str) -> Value {
    json!({ "var": { "system": system, "name": name } })
}

/// The run section of a `hybrid_series.json` case (tolerances as the fixture's hex bit patterns).
pub fn run_of(case: &Value) -> Value {
    let mut run = json!({
        "until_us": case["until_us"],
        "sample_interval_us": case["sample_interval_us"],
        "solver": case["solver"],
    });
    if !case["keyframe_interval_us"].is_null() {
        run["keyframe_interval_us"] = case["keyframe_interval_us"].clone();
    }
    run
}

/// Swift's `HybridFixtureExport.FallingBall` and its handlers (`parity_hybrid::ball_setup`) as a scenario.
pub fn ball_scenario(run: Value, kick: bool) -> Value {
    let v = var("ball", "v");
    let mut doc = json!({
        "schema": 1,
        "expression_systems": [{
            "name": "ball", "type_name": "Ball",
            "states": [
                { "name": "y", "der": "dy", "initial": 1.0, "rate": { "var": { "name": "v" } } },
                { "name": "v", "der": "dv", "initial": 0.0, "rate": { "const": -9.81 } }
            ],
            "outputs": [ { "name": "height", "initial": 1.0, "value": { "var": { "name": "y" } } } ],
            "stores": ["y", "v"]
        }],
        "run": run,
        "on_event": {
            "KICK": [
                { "set": { "target": { "system": "ball", "name": "v" },
                           "value": { "add": [v, { "const": 2.0 }] } } },
                { "schedule": { "tag": "KICK", "delay_us": 600000 } }
            ]
        },
        "on_state_event": [{
            "watch": { "system": "ball", "variable": "y", "below": 0.0 },
            "actions": [
                { "set": { "target": { "system": "ball", "name": "v" },
                           "value": { "mul": [{ "const": -0.8 }, v] } } },
                { "set": { "target": { "system": "ball", "name": "y" }, "value": { "const": 0.0 } } }
            ]
        }]
    });
    if kick {
        doc["events"] = json!([{ "at_us": 750000, "tag": "KICK" }]);
    }
    doc
}

/// The exporter's `pidWithEvents` (`parity_hybrid::pid_setup`) as a scenario.
pub fn pid_events_scenario(run: Value) -> Value {
    json!({
        "schema": 1,
        "model": { "systems": {
            "pid": { "type": "DiscretePID", "module": CPP, "stores": ["outsig", "refsig"],
                     "inputs": { "stepsize": 0.05, "p": 2.5, "plim": 10.0, "i": 0.3, "d": 0.01, "refsig": 1.0 },
                     "connections": [["outsig", "plant", "f"]] },
            "plant": { "type": "MassSpringDamper", "module": CPP, "stores": ["x1", "x2"],
                       "inputs": { "m": 2.0, "b": 0.7 }, "connections": [["x1", "pid", "insig"]] }
        } },
        "run": run,
        "events": [
            { "at_us": 1000000, "tag": "REF", "description": "2.0" },
            { "at_us": 2500000, "tag": "REF", "description": "-0.5" }
        ],
        "on_event": { "REF": [
            { "set": { "target": { "system": "pid", "name": "refsig", "set": "input" }, "value": "event_number" } }
        ] }
    })
}

/// The networked PID loop of Swift `HybridOracleTests` (c) (`hybrid_support::pid_loop(false)` with
/// `pid_handlers`): 5 s sampled every 100 ms, RK4, seed 42.
pub fn networked_pid_scenario() -> Value {
    json!({
        "schema": 1,
        "model": { "systems": {
            "plant": { "type": "MassSpringDamper", "module": CPP, "stores": ["x1"], "inputs": { "b": 50.0 },
                       "connections": [["x1", "pid", "insig"], ["x2", "pid", "dsig"]] },
            "pid": { "type": "DiscretePID", "module": CPP, "stores": ["outsig"],
                     "inputs": { "refsig": 1.0, "plim": 400.0, "stepsize": 0.3, "d": 1.0 } }
        } },
        "run": { "until_us": 5000000, "sample_interval_us": 100000, "seed": 42 },
        "on_event": { "ACTUATE": [
            { "set": { "target": { "system": "plant", "name": "f", "set": "input" }, "value": { "event_value": 0 } } }
        ] },
        "on_discrete_step": [
            { "schedule": { "tag": "ACTUATE", "values": [
                { "var": { "system": "pid", "name": "outsig", "set": "output" } } ] } }
        ]
    })
}

/// A dispatched event as the parity handlers log it: µs, tag, description.
pub type Logged = (i64, String, String);

/// What a scenario run recorded: store times, stored series (`system.name`, store order), dispatched events.
#[derive(Debug, Default)]
pub struct Recorded {
    pub time: Vec<f64>,
    pub series: Vec<(String, Vec<f64>)>,
    pub events: Vec<Logged>,
}

/// Reads the stores of `systems` and the drained events of `run`.
pub fn record(run: &mut ScenarioRun, systems: &[&str]) -> Recorded {
    let mut out = Recorded::default();
    let summary = run.summary();
    for system in systems {
        let entry = summary
            .systems
            .iter()
            .find(|s| s.path == *system)
            .expect("system");
        out.time = run.series_times(system).expect("times").to_vec();
        for name in &entry.stored {
            let s = run.series(system, name).expect("series").to_vec();
            out.series.push((format!("{system}.{name}"), s));
        }
    }
    for o in run.drain_observations().observations {
        if let ObservedPoint::Event {
            tag, description, ..
        } = o.point
        {
            out.events
                .push(((o.time_ns / 1000) as i64, tag, description));
        }
    }
    out
}

/// Steps `run` to its end, in slices of `slice` steps if given.
pub fn run_to_end(run: &mut ScenarioRun, slice: Option<u64>) -> RunOutcome {
    loop {
        let outcome = run.step(slice).expect("step");
        if outcome != RunOutcome::Suspended {
            return outcome;
        }
    }
}

/// Bitwise equality of two series, with the first difference.
pub fn same_bits(what: &str, a: &[f64], b: &[f64]) -> Result<(), String> {
    if a.len() != b.len() {
        return Err(format!("{what}: {} values vs {}", a.len(), b.len()));
    }
    match a
        .iter()
        .zip(b)
        .position(|(x, y)| x.to_bits() != y.to_bits())
    {
        Some(i) => Err(format!("{what}[{i}]: {:e} vs {:e}", a[i], b[i])),
        None => Ok(()),
    }
}
