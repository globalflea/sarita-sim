// Copyright (c) 2026 the Sarita project authors

//! Models, handlers and recorders of `parity_hybrid_series.rs`, rebuilt from the exporter that recorded
//! `dynamics/tests/fixtures/hybrid_series.json` (`HybridFixtureExport`).

use sarita_sim::hybrid::sarita_sim_dynamics::library::{DiscretePID, MassSpringDamper};
use sarita_sim::hybrid::sarita_sim_dynamics::{
    DynError, Dynamics, LeafData, LeafSystem, Simulation, SystemId, VarRef,
};
use sarita_sim::hybrid::{
    HybridContext, HybridHandler, HybridRunObserver, HybridSimulation, STATE_EVENT_TAG,
};
use sarita_sim::{
    FutureEventList, Scheduled, SimEvent, SimObservation, SimObservationPoint, SimulationClock,
    VirtualTime,
};

/// Swift `HybridFixtureExport.FallingBall`: `y' = v`, `v' = −9.81`, output `height = y`, in Swift's `doStep`
/// order.
pub struct FallingBall {
    y: VarRef,
    dy: VarRef,
    v: VarRef,
    dv: VarRef,
    height: VarRef,
}

impl FallingBall {
    pub fn build(d: &mut LeafData, y0: f64) -> Self {
        let (y, dy) = d.state("y", "dy", y0, "height");
        let (v, dv) = d.state("v", "dv", 0.0, "velocity");
        let height = d.output("height", y0, "height");
        Self {
            y,
            dy,
            v,
            dv,
            height,
        }
    }
}

impl Dynamics for FallingBall {
    fn type_name(&self) -> &str {
        "Ball"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        let v = d.states.get(self.v);
        d.ders.set(self.dy, v)?;
        d.ders.set(self.dv, -9.81)?;
        let y = d.states.get(self.y);
        d.outputs.set(self.height, y)
    }
}

/// One dispatched FEL event as the exporter's `EventLog` keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    pub micros: i64,
    pub tag: String,
    pub description: String,
}

/// The exporter's `eventHandler` closures (ball: bounce and kick; PID: `REF`), logging every dispatched event.
pub enum Model {
    Ball(SystemId),
    Pid(SystemId),
}

pub struct Handler {
    pub model: Model,
    pub log: Vec<Logged>,
}

fn micros(t: VirtualTime) -> i64 {
    i64::try_from(t.as_micros()).expect("µs in range")
}

impl HybridHandler<DynError> for Handler {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        self.log.push(Logged {
            micros: micros(event.time),
            tag: event.payload.tag.clone(),
            description: event.payload.description.clone(),
        });
        match self.model {
            Model::Ball(ball) => match event.payload.tag.as_str() {
                STATE_EVENT_TAG => {
                    let d = ctx.simulation_mut().model_mut().leaf_mut(ball)?;
                    let v = d.states.get_scalar("v")?;
                    d.states.set_scalar("v", -0.8 * v)?;
                    d.states.set_scalar("y", 0.0)?;
                }
                "KICK" => {
                    let d = ctx.simulation_mut().model_mut().leaf_mut(ball)?;
                    let v = d.states.get_scalar("v")?;
                    d.states.set_scalar("v", v + 2.0)?;
                    ctx.schedule_tag(VirtualTime::from_millis(600).expect("600 ms"), "KICK");
                }
                _ => {}
            },
            Model::Pid(pid) => {
                // Swift: `if event.tag == "REF", let value = Double(event.eventDescription)`.
                if event.payload.tag == "REF"
                    && let Ok(value) = event.payload.description.parse::<f64>()
                {
                    ctx.simulation_mut()
                        .model_mut()
                        .leaf_mut(pid)?
                        .inputs
                        .set_scalar("refsig", value)?;
                }
            }
        }
        Ok(())
    }
}

/// Times of the event observations (the exporter's `EventLog` reads its events from them).
#[derive(Default)]
pub struct EventTimes {
    pub micros: Vec<i64>,
}

impl HybridRunObserver<DynError> for EventTimes {
    fn observe(&mut self, o: &SimObservation, _sim: &Simulation) -> Result<bool, DynError> {
        if let SimObservationPoint::Event { .. } = o.point {
            self.micros.push(micros(o.time));
        }
        Ok(false)
    }
}

/// The bridge, the handler and the systems in the exporter's order (its `Setup`).
pub type Setup = (HybridSimulation, Handler, Vec<(String, SystemId)>);

/// The exporter's `ballSetup`: ball named `ball` storing `y`, `v`, watcher `y < 0`; `KICK` at 750 ms if `kick`.
/// Returns the bridge, the handler and the systems in the exporter's order.
pub fn ball_setup(kick: bool) -> Result<Setup, DynError> {
    let mut sim = Simulation::new();
    let ball = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(|d| FallingBall::build(d, 1.0)));
    sim.model_mut().store(ball, "y")?;
    sim.model_mut().store(ball, "v")?;
    sim.model_mut()
        .leaf_mut(ball)?
        .add_break_smaller("y", 0.0)?;
    sim.model_mut().add_root(ball, Some("ball"))?;
    let mut fel = FutureEventList::new();
    if kick {
        fel.schedule(
            VirtualTime::from_millis(750).expect("750 ms"),
            0,
            SimEvent::tagged("KICK"),
        );
    }
    let hybrid = HybridSimulation::new(sim, SimulationClock::new(), fel);
    let handler = Handler {
        model: Model::Ball(ball),
        log: Vec::new(),
    };
    Ok((hybrid, handler, vec![("ball".to_string(), ball)]))
}

/// The exporter's `pidWithEvents`: `DiscretePID` `pid` (inputs set, storing `outsig`, `refsig`) and
/// `MassSpringDamper` `plant` (m 2, b 0.7, storing `x1`, `x2`), `pid.outsig -> plant.f`, `plant.x1 -> pid.insig`,
/// `REF` events at 1 s ("2.0") and 2.5 s ("-0.5").
pub fn pid_setup() -> Result<Setup, DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let pid = m.insert_leaf(LeafSystem::new(DiscretePID::build));
    for (name, value) in [
        ("stepsize", 0.05),
        ("p", 2.5),
        ("plim", 10.0),
        ("i", 0.3),
        ("d", 0.01),
        ("refsig", 1.0),
    ] {
        m.leaf_mut(pid)?.inputs.set_scalar(name, value)?;
    }
    m.store(pid, "outsig")?;
    m.store(pid, "refsig")?;
    let msd = m.insert_leaf(LeafSystem::new(MassSpringDamper::build));
    m.leaf_mut(msd)?.inputs.set_scalar("m", 2.0)?;
    m.leaf_mut(msd)?.inputs.set_scalar("b", 0.7)?;
    m.store(msd, "x1")?;
    m.store(msd, "x2")?;
    m.connect(pid, "outsig", msd, "f")?;
    m.connect(msd, "x1", pid, "insig")?;
    m.add_root(pid, Some("pid"))?;
    m.add_root(msd, Some("plant"))?;
    let mut fel = FutureEventList::new();
    fel.schedule(
        VirtualTime::from_secs(1).expect("1 s"),
        0,
        SimEvent::new("REF", "2.0"),
    );
    fel.schedule(
        VirtualTime::from_millis(2_500).expect("2.5 s"),
        0,
        SimEvent::new("REF", "-0.5"),
    );
    let hybrid = HybridSimulation::new(sim, SimulationClock::new(), fel);
    let handler = Handler {
        model: Model::Pid(pid),
        log: Vec::new(),
    };
    Ok((
        hybrid,
        handler,
        vec![("pid".to_string(), pid), ("plant".to_string(), msd)],
    ))
}
