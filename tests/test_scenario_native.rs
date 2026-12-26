// Copyright (c) 2026 the Sarita project authors

//! The native registry: a native system type and a native action registered from
//! Rust, and the built-in example `sarita.schedule_random_delay`, equal a hand-written Rust model bit for bit;
//! unknown and failing natives are errors with paths; documents given through `from_json` (the C path) see the
//! built-in registry only.

#![cfg(feature = "scenario")]

mod param_support;
mod scenario_support;

use param_support::{NATIVE_MODULE, param_gain};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, Registry, Simulation};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridRunRequest, HybridSimulation};
use sarita_sim::scenario::{
    NativeArgs, ObservedPoint, RANDOM_DELAY, RunOutcome, ScenarioDocument, ScenarioRegistry,
    ScenarioRun, ScenarioRunError,
};
use sarita_sim::{
    FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime, Xoshiro256StarStar,
};
use scenario_support::{run_to_end, same_bits};
use serde_json::{Value, json};

const MAX_US: u64 = 200_000;

/// A native action registered from Rust: multiplies `g`'s `gain` parameter by `args[0]`.
fn scale_gain(ctx: &mut HybridContext<'_>, args: &NativeArgs<'_>) -> Result<(), ScenarioRunError> {
    let factor = args.values.first().copied().unwrap_or(1.0);
    let model = ctx.simulation_mut().model_mut();
    let id = model.find("g")?;
    let pars = &mut model.leaf_mut(id)?.pars;
    let gain = pars.get_vector("gain")?[0];
    pars.set_vector("gain", &[gain * factor])?;
    Ok(())
}

fn registry() -> ScenarioRegistry {
    let mut registry = ScenarioRegistry::built_in();
    registry.register_system(NATIVE_MODULE, "ParamGain", param_gain);
    registry.register_action("test.scale_gain", scale_gain);
    registry
}

fn scenario() -> Value {
    json!({
        "schema": 1,
        "model": { "systems": { "g": { "type": "ParamGain", "module": NATIVE_MODULE, "stores": ["z", "y"] } } },
        "run": { "until_us": 2000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000, "seed": 7 },
        "events": [ { "at_us": 300000, "tag": "JUMP" } ],
        "on_event": { "JUMP": [
            { "native": { "name": "test.scale_gain", "args": [ { "const": 1.5 } ] } },
            { "native": { "name": RANDOM_DELAY, "text": "JUMP", "args": [ { "const": MAX_US as f64 } ] } }
        ] }
    })
}

/// The same behaviour written by hand.
struct Jumps(Vec<u64>);

impl HybridHandler<DynError> for Jumps {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        self.0.push(event.time.ticks());
        let model = ctx.simulation_mut().model_mut();
        let id = model.find("g")?;
        let pars = &mut model.leaf_mut(id)?.pars;
        let gain = pars.get_vector("gain")?[0];
        pars.set_vector("gain", &[gain * 1.5])?;
        let delay = ctx.oracle().generator().next_u64() % (MAX_US + 1);
        let delay = VirtualTime::from_micros(delay)
            .map_err(|e| DynError::InvalidConfiguration(e.to_string()))?;
        ctx.schedule(delay, 0, SimEvent::tagged("JUMP"));
        Ok(())
    }
}

#[test]
fn native_system_type_and_actions_equal_the_hand_written_model_bit_for_bit() {
    let doc = ScenarioDocument::from_json(&scenario().to_string()).expect("document");
    let mut run = ScenarioRun::with_registry(doc, &registry()).expect("run");
    assert_eq!(run_to_end(&mut run, Some(41)), RunOutcome::Finished);
    let jumps: Vec<u64> = run
        .drain_observations()
        .observations
        .into_iter()
        .filter(|o| matches!(&o.point, ObservedPoint::Event { tag, .. } if tag == "JUMP"))
        .map(|o| o.time_ns)
        .collect();

    let mut sim = Simulation::new();
    let id = sim.model_mut().insert_leaf(param_gain().expect("leaf"));
    sim.model_mut().add_root(id, Some("g")).expect("root");
    for s in ["z", "y"] {
        sim.model_mut().store(id, s).expect("store");
    }
    let us = |n: u64| VirtualTime::from_micros(n).expect("t");
    let mut fel = FutureEventList::new();
    fel.schedule(us(300_000), 0, SimEvent::tagged("JUMP"));
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), fel);
    let request = HybridRunRequest::new(us(2_000_000), us(10_000));
    let mut hand = Jumps(Vec::new());
    hybrid
        .run(&request, &mut Xoshiro256StarStar::new(7), &mut hand, None)
        .expect("run");
    let store = hybrid.simulation().model().results(id).expect("store");

    assert!(hand.0.len() > 5, "{} jumps", hand.0.len());
    assert_eq!(jumps, hand.0, "the same random delays");
    same_bits("time", run.series_times("g").expect("t"), store.times()).unwrap();
    for name in ["z", "y"] {
        same_bits(
            name,
            run.series("g", name).expect("s"),
            store.series(name).expect("s"),
        )
        .unwrap();
    }
}

#[test]
fn a_scrub_replays_the_native_draws() {
    let doc = ScenarioDocument::from_json(&scenario().to_string()).expect("document");
    let mut run = ScenarioRun::with_registry(doc, &registry()).expect("run");
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    let first = run.series("g", "z").expect("z").to_vec();
    let t = VirtualTime::from_micros(1_000_000).expect("t");
    while run.scrub(t, Some(64)).expect("scrub") == RunOutcome::Suspended {}
    assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    same_bits("z after scrub", run.series("g", "z").expect("z"), &first).unwrap();
}

/// The error of a call that must fail (`ScenarioRun` is not `Debug`, so `expect_err` is not available).
fn refused<T, E>(result: Result<T, E>) -> E {
    match result {
        Ok(_) => panic!("accepted"),
        Err(e) => e,
    }
}

#[test]
fn unknown_and_failing_natives_are_errors() {
    let doc = ScenarioDocument::from_json(&scenario().to_string()).expect("document");
    // Without the registry's native action (a plain dynamics registry with the system type: no native actions).
    let mut systems = Registry::built_in();
    systems.register(NATIVE_MODULE, "ParamGain", param_gain);
    let error = refused(ScenarioRun::new(doc.clone(), &systems));
    assert_eq!(
        (error.kind(), error.path()),
        ("unknown_native", Some("on_event.JUMP[0].native.name"))
    );
    // `from_json` (the C path) has the built-in registry: no ParamGain, no test action.
    let error = refused(ScenarioRun::from_json(&scenario().to_string()));
    assert_eq!(error.path(), Some("model"));
    // An empty name is refused before building.
    let mut bad = scenario();
    bad["on_event"]["JUMP"][0]["native"]["name"] = json!("");
    let error = refused(ScenarioDocument::from_json(&bad.to_string()));
    assert_eq!(
        (error.kind(), error.path()),
        ("empty_name", Some("on_event.JUMP[0].native.name"))
    );
    // The built-in example without its tag fails the run with the action's name.
    let mut bad = scenario();
    bad["on_event"]["JUMP"][1]["native"]
        .as_object_mut()
        .expect("object")
        .remove("text");
    let doc = ScenarioDocument::from_json(&bad.to_string()).expect("document");
    let mut run = ScenarioRun::with_registry(doc, &registry()).expect("run");
    let error = refused(run.step(None));
    assert_eq!(error.kind(), "handler");
    assert!(error.to_string().contains(RANDOM_DELAY), "{error}");
    // Round trip of the action.
    let parsed = ScenarioDocument::from_json(&scenario().to_string()).expect("document");
    assert_eq!(
        ScenarioDocument::from_json(&parsed.to_json()).expect("again"),
        parsed
    );
    assert_eq!(
        registry().action_names().collect::<Vec<_>>(),
        [RANDOM_DELAY, "test.scale_gain"]
    );
}
