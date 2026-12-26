// Copyright (c) 2026 the Sarita project authors

//! Hand-written Rust models with parameters and their scenario documents, for the bit-for-bit
//! parity tests of parameters as data: an oscillator whose gains are parameters (as an expression system) and a
//! native system type registered in a `Registry` (as a `model` system) whose gains are parameters too.

#![allow(dead_code)]

use sarita_sim::hybrid::sarita_sim_dynamics::{
    DynError, Dynamics, LeafData, LeafSystem, ParameterSet, Registry, Simulation, VarRef,
};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridRunRequest, HybridSimulation};
use sarita_sim::{
    FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime, Xoshiro256StarStar,
};
use serde_json::{Value, json};

pub const NATIVE_MODULE: &str = "test.native";

fn vector(p: &ParameterSet, name: &str, i: usize) -> Result<f64, DynError> {
    Ok(p.get_vector(name)?[i])
}

fn matrix(p: &ParameterSet, name: &str, r: usize, c: usize) -> Result<f64, DynError> {
    Ok(p.get_matrix(name)?[r][c])
}

/// `x' = v`, `v' = −(k·x) − (c[1]·v + M[1][1]·x)`, `y = x + M[0][1]·v`, parameters `k` (a scalar: a vector of one
/// value), `c` (a vector) and `M` (a matrix).
pub struct Oscillator {
    x: VarRef,
    v: VarRef,
    dx: VarRef,
    dv: VarRef,
}

impl Dynamics for Oscillator {
    fn type_name(&self) -> &str {
        "Oscillator"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let (x, v) = (d.states.get(self.x), d.states.get(self.v));
        let k = vector(&d.pars, "k", 0)?;
        let c1 = vector(&d.pars, "c", 1)?;
        let (m01, m11) = (matrix(&d.pars, "M", 0, 1)?, matrix(&d.pars, "M", 1, 1)?);
        d.ders.set(self.dx, v)?;
        d.ders.set(self.dv, -(k * x) - (c1 * v + m11 * x))?;
        d.outputs.set_scalar("y", x + m01 * v)
    }
}

pub fn oscillator_leaf() -> LeafSystem {
    LeafSystem::new(|d: &mut LeafData| {
        d.pars.register_vector("k", &[4.0], "");
        d.pars.register_vector("c", &[0.1, 0.3], "");
        d.pars
            .register_matrix("M", &[vec![1.0, 0.5], vec![0.25, 2.0]], "");
        let (x, dx) = d.state("x", "dx", 1.0, "");
        let (v, dv) = d.state("v", "dv", 0.0, "");
        d.output("y", 1.0, "");
        Oscillator { x, v, dx, dv }
    })
}

/// A native system type for the registry: `z' = (gain·u + offsets[1]) − table[1][0]·z`, output `y = z`.
pub struct ParamGain {
    z: VarRef,
    dz: VarRef,
}

impl Dynamics for ParamGain {
    fn type_name(&self) -> &str {
        "ParamGain"
    }

    fn module_name(&self) -> &str {
        NATIVE_MODULE
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let z = d.states.get(self.z);
        let u = d.inputs.get_scalar("u")?;
        let gain = vector(&d.pars, "gain", 0)?;
        let offset = vector(&d.pars, "offsets", 1)?;
        let t10 = matrix(&d.pars, "table", 1, 0)?;
        d.ders.set(self.dz, (gain * u + offset) - t10 * z)?;
        d.outputs.set_scalar("y", z)
    }
}

pub fn param_gain() -> Result<LeafSystem, DynError> {
    Ok(LeafSystem::new(|d: &mut LeafData| {
        d.pars.register_vector("gain", &[2.0], "");
        d.pars.register_vector("offsets", &[0.1, 0.2, 0.3], "");
        d.pars
            .register_matrix("table", &[vec![1.0, 2.0], vec![3.0, 4.0]], "");
        d.input("u", 1.0, "");
        let (z, dz) = d.state("z", "dz", 0.0, "");
        d.output("y", 0.0, "");
        ParamGain { z, dz }
    }))
}

/// The built-in registry plus `ParamGain`.
pub fn registry() -> Registry {
    let mut registry = Registry::built_in();
    registry.register(NATIVE_MODULE, "ParamGain", param_gain);
    registry
}

fn p(system: &str, name: &str, element: Option<usize>) -> Value {
    let mut v = json!({ "system": system, "name": name, "set": "parameter" });
    if let Some(e) = element {
        v["element"] = json!(e);
    }
    v
}

fn set(target: Value, value: Value) -> Value {
    json!({ "set": { "target": target, "value": value } })
}

/// The oscillator as an expression system; `M[1][1]` = 1.5 at the start; at 1 s `TUNE` sets `k` = 9, `c[1]` += 0.2,
/// `M[1][1]` ×= 0.5.
pub fn oscillator_scenario() -> Value {
    let par = |name: &str, e: Option<usize>| {
        let mut v = json!({ "name": name, "set": "parameter" });
        if let Some(e) = e {
            v["element"] = json!(e);
        }
        json!({ "var": v })
    };
    let own = |name: &str| json!({ "var": { "name": name } });
    let rate_v = json!({ "sub": [
        { "neg": { "mul": [par("k", None), own("x")] } },
        { "add": [ { "mul": [par("c", Some(1)), own("v")] }, { "mul": [par("M", Some(3)), own("x")] } ] } ] });
    json!({
        "schema": 1,
        "expression_systems": [{ "name": "osc", "type_name": "Oscillator",
            "parameters": [ { "name": "k", "value": 4.0 }, { "name": "c", "value": [0.1, 0.3] },
                            { "name": "M", "value": [[1.0, 0.5], [0.25, 2.0]] } ],
            "states": [ { "name": "x", "der": "dx", "initial": 1.0, "rate": own("v") },
                        { "name": "v", "der": "dv", "initial": 0.0, "rate": rate_v } ],
            "outputs": [ { "name": "y", "initial": 1.0,
                           "value": { "add": [own("x"), { "mul": [par("M", Some(1)), own("v")] }] } } ],
            "stores": ["x", "v", "y"] }],
        "initial": [ { "target": p("osc", "M", Some(3)), "value": 1.5 } ],
        "run": { "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000 },
        "events": [ { "at_us": 1000000, "tag": "TUNE" } ],
        "on_event": { "TUNE": [
            set(p("osc", "k", None), json!({ "const": 9.0 })),
            set(p("osc", "c", Some(1)), json!({ "add": [ { "var": p("osc", "c", Some(1)) }, { "const": 0.2 } ] })),
            set(p("osc", "M", Some(3)), json!({ "mul": [ { "var": p("osc", "M", Some(3)) }, { "const": 0.5 } ] }))
        ] }
    })
}

/// `ParamGain` as a `model` system; `gain` = 3 and `table[1][0]` = 0.5 at the start; `offsets[1]` = 1 at 0.5 s;
/// `gain` doubled at 1 s.
pub fn param_gain_scenario() -> Value {
    json!({
        "schema": 1,
        "model": { "systems": { "g": { "type": "ParamGain", "module": NATIVE_MODULE, "stores": ["z", "y"] } } },
        "initial": [ { "target": p("g", "gain", None), "value": 3.0 },
                     { "target": p("g", "table", Some(2)), "value": 0.5 } ],
        "run": { "until_us": 2000000, "sample_interval_us": 10000 },
        "events": [ { "at_us": 500000, "tag": "OFFSET" }, { "at_us": 1000000, "tag": "GAIN" } ],
        "on_event": {
            "OFFSET": [ set(p("g", "offsets", Some(1)), json!({ "const": 1.0 })) ],
            "GAIN": [ set(p("g", "gain", None), json!({ "mul": [ { "var": p("g", "gain", None) }, { "const": 2.0 } ] })) ]
        }
    })
}

/// The hand-written handlers of both scenarios: the same writes through the dynamics API.
pub struct Writes {
    pub system: &'static str,
}

fn edit(
    ctx: &mut HybridContext<'_>,
    system: &str,
    f: impl FnOnce(&mut ParameterSet) -> Result<(), DynError>,
) -> Result<(), DynError> {
    let model = ctx.simulation_mut().model_mut();
    let id = model.find(system)?;
    f(&mut model.leaf_mut(id)?.pars)
}

impl HybridHandler<DynError> for Writes {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        edit(ctx, self.system, |pars| match event.payload.tag.as_str() {
            "TUNE" => {
                pars.set_vector("k", &[9.0])?;
                let c = pars.get_vector("c")?.to_vec();
                pars.set_vector("c", &[c[0], c[1] + 0.2])?;
                let mut m = pars.get_matrix("M")?.to_vec();
                m[1][1] *= 0.5;
                pars.set_matrix("M", &m)
            }
            "OFFSET" => {
                let o = pars.get_vector("offsets")?.to_vec();
                pars.set_vector("offsets", &[o[0], 1.0, o[2]])
            }
            "GAIN" => {
                let g = pars.get_vector("gain")?[0];
                pars.set_vector("gain", &[g * 2.0])
            }
            _ => Ok(()),
        })
    }
}

/// Runs `leaf` as root `name` storing `stores`, with `setup` applied to its parameters first and the events of
/// `events` (µs, tag), to `until_us` sampled every 10 ms (RK4); returns the store's time column and series.
pub fn run_hand_written(
    leaf: LeafSystem,
    name: &'static str,
    stores: &[&str],
    setup: impl FnOnce(&mut ParameterSet) -> Result<(), DynError>,
    events: &[(u64, &str)],
    until_us: u64,
) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut sim = Simulation::new();
    let id = sim.model_mut().insert_leaf(leaf);
    sim.model_mut().add_root(id, Some(name)).expect("root");
    for s in stores {
        sim.model_mut().store(id, s).expect("store");
    }
    setup(&mut sim.model_mut().leaf_mut(id).expect("leaf").pars).expect("setup");
    let mut fel = FutureEventList::new();
    for (at, tag) in events {
        fel.schedule(
            VirtualTime::from_micros(*at).expect("t"),
            0,
            SimEvent::tagged(*tag),
        );
    }
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), fel);
    let us = |n: u64| VirtualTime::from_micros(n).expect("t");
    let request = HybridRunRequest::new(us(until_us), us(10_000));
    let mut handler = Writes { system: name };
    hybrid
        .run(
            &request,
            &mut Xoshiro256StarStar::new(0),
            &mut handler,
            None,
        )
        .expect("run");
    let store = hybrid.simulation().model().results(id).expect("store");
    let series = stores
        .iter()
        .map(|s| store.series(s).expect("series").to_vec())
        .collect();
    (store.times().to_vec(), series)
}
