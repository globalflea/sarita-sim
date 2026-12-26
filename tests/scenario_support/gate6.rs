// Copyright (c) 2026 the Sarita project authors

//! Gate 6's networked PID loop (`hybrid_monitor_support::pid`, Swift `ExplorerFixtures.networkedPID`) as a scenario
//! document, for exploration through the C interface.
//!
//! The actuator's memory (latched fault, time of the last packet) lives in the inputs of an expression system `act`
//! with no states. Scenarios have no conditionals, so the hand-written handler's `if`s are arithmetic on 0/1 values,
//! exact in IEEE (`x·1 = x`, `x·0 = ±0`, `x ± 0 = x`), and an event the handler would not schedule is scheduled
//! 1000 s later instead, after the run's end (3 s), where it is never dispatched: no extra observation, no extra
//! choice, the same draws.

use serde_json::{Value, json};

use super::CPP;

fn v(system: &str, name: &str) -> Value {
    json!({ "var": { "system": system, "name": name } })
}

fn c(x: f64) -> Value {
    json!({ "const": x })
}

fn op(name: &str, a: Value, b: Value) -> Value {
    json!({ name: [a, b] })
}

/// `1 − x`.
fn not(x: Value) -> Value {
    op("sub", c(1.0), x)
}

/// `then` when `flag` is 0, else `1000 + then`: an event the hand-written model does not schedule goes past the end.
fn delay_unless(flag: Value, then: f64) -> Value {
    op("add", c(then), op("mul", flag, c(1000.0)))
}

fn set(system: &str, name: &str, value: Value) -> Value {
    json!({ "set": { "target": { "system": system, "name": name }, "value": value } })
}

/// The settling monitor: `◇[≤0.5 s] □[≤0.1 s] (x ∈ [0.48, 0.52])`, read as □, stopping the run at a violation.
pub fn settles_monitor() -> Value {
    json!({
        "schema": 1, "name": "settling",
        "signals": [ { "name": "x", "value": { "var": { "system": "plant", "name": "x1", "set": "state" } } } ],
        "formulas": [ { "name": "settles", "formula": { "op": "eventually_within", "d_us": 500000,
            "f": { "op": "always_within", "d_us": 100000, "f": { "op": "atom",
                "atom": { "kind": "within", "name": "x", "value": { "signal": "x" }, "lower": 0.48, "upper": 0.52 } } } } } ],
        "stop_on_violation": true
    })
}

/// The loop: 3 s sampled every 10 ms, RK4, seed 11 (gate 6's), keyframes every 500 ms (for scrubbing a replay).
pub fn networked_pid() -> Value {
    let latched = v("act", "latched");
    let trip = v("act", "trip");
    let force = v("plant", "f");
    json!({
        "schema": 1,
        "model": { "systems": {
            "plant": { "type": "MassSpringDamper", "module": CPP,
                       "inputs": { "m": 1.0, "b": 20.0, "k": 50.0, "f": 25.0 },
                       "connections": [["x1", "pid", "insig"]] },
            "pid": { "type": "DiscretePID", "module": CPP,
                     "inputs": { "p": 50.0, "refsig": 1.0, "plim": 1000.0, "stepsize": 0.1 } }
        } },
        "expression_systems": [ { "name": "act", "type_name": "Actuator", "inputs": [
            { "name": "latched", "initial": 0.0 }, { "name": "last", "initial": 0.0 },
            { "name": "trip", "initial": 0.0 } ] } ],
        "initial": [
            { "target": { "system": "plant", "name": "x1", "set": "state" }, "value": 0.5 },
            { "target": { "system": "plant", "name": "x2", "set": "state" }, "value": 0.0 }
        ],
        "run": { "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000, "seed": 11 },
        "events": [ { "at_us": 250000, "tag": "WATCHDOG", "values": [0.0] } ],
        "on_event": {
            "ACTUATE": [
                set("plant", "f", op("add", op("mul", force.clone(), latched.clone()),
                                     op("mul", json!({ "event_value": 0 }), not(latched.clone())))),
                set("act", "last", op("add", op("mul", v("act", "last"), latched.clone()),
                                      op("mul", json!("time"), not(latched.clone())))),
                { "schedule": { "tag": "WATCHDOG", "delay_s": delay_unless(latched.clone(), 0.25),
                                "values": [ "time" ] } }
            ],
            "WATCHDOG": [
                set("act", "trip", op("mul", not(latched.clone()),
                                      op("eq", json!({ "event_value": 0 }), v("act", "last")))),
                set("act", "latched", op("add", latched, trip.clone())),
                set("plant", "f", op("sub", force.clone(), op("mul", force, trip.clone()))),
                { "schedule": { "tag": "UNLATCH", "delay_s": delay_unless(not(trip), 1.0) } }
            ],
            "UNLATCH": [ set("act", "latched", c(0.0)) ]
        },
        "on_discrete_step": [ { "bernoulli": { "site": "pid->plant", "p": c(0.01), "else": [
            { "schedule": { "tag": "ACTUATE", "delay_us": 5000,
                            "values": [ { "var": { "system": "pid", "name": "outsig", "set": "output" } } ] } } ] } } ],
        "monitors": [ settles_monitor() ]
    })
}

/// Exploration options: deviation-bounded, `max_deviations` at choice indices below 500.
pub fn bounded(max_deviations: usize) -> Value {
    json!({ "schema": 1, "strategy": { "kind": "deviation_bounded", "max_deviations": max_deviations,
                                       "max_choice_index": 500 } })
}
