// Copyright (c) 2026 the Sarita project authors

//! A small queueing model for the scrubber tests and the scrub trace recorder: one `"cpu"` resource (capacity 1),
//! arrivals pre-scheduled at given times, and one handler used by the original run and by every replay.
//!
//! An `arrive` (requester n) is admitted with probability 3/4 (a choice point `admit`, one draw), draws a priority
//! (one more draw), requests the cpu and, when granted, schedules its `depart` 130 µs later; a `depart` releases
//! the cpu and schedules the next holder's departure 130 µs after that. A `tick` does nothing. With arrivals on
//! multiples of 100 µs every event time is `100 a + 130 b` with fewer than 10 departures, so no two events share a
//! microsecond (the trace spec's assumption).

#![allow(dead_code)]

use sarita_sim::{
    ChoiceOracle, ChoicePoint, FutureEventList, RecordingOracle, ReplayContext, ReplayOracle,
    RequesterId, RngSnapshot, Scheduled, ScrubTargets, SimEvent, SimulationClock,
    SimulationResource, VirtualTime, Xoshiro256StarStar,
};

pub const SERVICE_US: u64 = 130;
pub type Event = Scheduled<SimEvent>;

pub fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

/// Whatever a handler draws and decides through.
pub trait AsOracle {
    fn oracle(&mut self) -> Result<&mut dyn ChoiceOracle, String>;
}

impl AsOracle for Option<Xoshiro256StarStar> {
    fn oracle(&mut self) -> Result<&mut dyn ChoiceOracle, String> {
        match self {
            Some(generator) => Ok(generator),
            None => Err("no generator".into()),
        }
    }
}

impl AsOracle for Xoshiro256StarStar {
    fn oracle(&mut self) -> Result<&mut dyn ChoiceOracle, String> {
        Ok(self)
    }
}

impl AsOracle for RecordingOracle<Xoshiro256StarStar> {
    fn oracle(&mut self) -> Result<&mut dyn ChoiceOracle, String> {
        Ok(self)
    }
}

impl AsOracle for ReplayOracle {
    fn oracle(&mut self) -> Result<&mut dyn ChoiceOracle, String> {
        Ok(self)
    }
}

#[derive(Debug, Clone)]
pub struct Model {
    pub clock: SimulationClock,
    pub fel: FutureEventList<SimEvent>,
    pub cpu: SimulationResource,
}

impl Model {
    /// Arrivals (requesters 1, 2, …) at these µs.
    pub fn arrivals(times: &[u64]) -> Self {
        let mut model = Self::empty();
        for (n, &t) in (1u64..).zip(times) {
            model
                .fel
                .schedule(us(t), 0, SimEvent::new("arrive", n.to_string()));
        }
        model
    }

    /// Events that do nothing, at these µs.
    pub fn ticks(times: &[u64]) -> Self {
        let mut model = Self::empty();
        for &t in times {
            model.fel.schedule(us(t), 0, SimEvent::tagged("tick"));
        }
        model
    }

    fn empty() -> Self {
        Self {
            clock: SimulationClock::new(),
            fel: FutureEventList::new(),
            cpu: SimulationResource::new("cpu", 1).expect("capacity 1"),
        }
    }

    pub fn targets(&mut self) -> ScrubTargets<'_, SimEvent> {
        ScrubTargets::new(&mut self.clock, &mut self.fel).with_resource(&mut self.cpu)
    }

    /// The pending events without their ids (ids are never reused, so a replay's new events get new ids).
    pub fn pending(&self) -> Vec<(VirtualTime, i32, u64, SimEvent)> {
        self.fel
            .iter()
            .map(|e| (e.time, e.priority, e.sequence, e.payload.clone()))
            .collect()
    }

    /// The cpu's whole state as its exact JSON (doubles as bit patterns).
    pub fn cpu_state(&self) -> String {
        serde_json::to_string(&self.cpu.snapshot()).expect("encodes")
    }
}

fn requester(event: &Event) -> Result<u64, String> {
    event
        .payload
        .description
        .parse()
        .map_err(|_| format!("bad requester in {event}"))
}

/// The model's handler, for the original run and every replay.
pub fn handle<G: AsOracle>(
    event: Event,
    ctx: &mut ReplayContext<'_, '_, SimEvent, G>,
) -> Result<(), String> {
    let now = ctx.now();
    let later = now.checked_add(us(SERVICE_US)).map_err(|e| e.to_string())?;
    match event.payload.tag.as_str() {
        "arrive" => {
            let n = requester(&event)?;
            let oracle = ctx.generator().oracle()?;
            let admitted = oracle
                .choose_bernoulli(&ChoicePoint::custom("admit"), 0.75)
                .map_err(|e| e.to_string())?;
            if !admitted {
                return Ok(());
            }
            let priority = (oracle.generator().next_u64() % 3) as i64;
            let cpu = ctx.resource_mut("cpu").ok_or("no cpu")?;
            let granted = cpu
                .request_with_priority(RequesterId(n), priority, now)
                .map_err(|e| e.to_string())?;
            if granted {
                ctx.fel_mut()
                    .schedule(later, 0, SimEvent::new("depart", n.to_string()));
            }
        }
        "depart" => {
            let n = requester(&event)?;
            let cpu = ctx.resource_mut("cpu").ok_or("no cpu")?;
            let next = cpu
                .release(RequesterId(n), now)
                .map_err(|e| e.to_string())?;
            if let Some(next) = next {
                ctx.fel_mut()
                    .schedule(later, 0, SimEvent::new("depart", next.0.to_string()));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Runs the model from where it is to `end` (µs), calling `capture` at each of `keyframes` (µs, ascending) once
/// every event at or before it is handled. Returns the dispatched events as `(µs, tag)`.
pub fn run<G: AsOracle>(
    model: &mut Model,
    generator: &mut G,
    end: u64,
    keyframes: &[u64],
    capture: &mut dyn FnMut(&ScrubTargets<'_, SimEvent>, &mut G),
) -> Result<Vec<(u64, String)>, String> {
    let mut dispatched = Vec::new();
    let mut pending_kfs = keyframes.iter().copied().peekable();
    loop {
        let next = model.fel.peek().map(|e| e.time);
        while let Some(&k) = pending_kfs.peek() {
            if k > end || next.is_some_and(|t| t <= us(k)) {
                break;
            }
            model.clock.advance_to(us(k)).map_err(|e| e.to_string())?;
            capture(&model.targets(), generator);
            pending_kfs.next();
        }
        match next {
            Some(t) if t <= us(end) => {
                let event = model.fel.pop().ok_or("vanished")?;
                model.clock.advance_to(t).map_err(|e| e.to_string())?;
                dispatched.push((t.as_micros(), event.payload.tag.clone()));
                let mut targets = model.targets();
                handle(event, &mut ReplayContext::new(&mut targets, generator))?;
            }
            _ => break,
        }
    }
    model.clock.advance_to(us(end)).map_err(|e| e.to_string())?;
    Ok(dispatched)
}

/// A run with no keyframes.
pub fn run_plain<G: AsOracle>(
    model: &mut Model,
    generator: &mut G,
    end: u64,
) -> Result<Vec<(u64, String)>, String> {
    run(model, generator, end, &[], &mut |_, _| {})
}

pub fn rng_state(generator: &Xoshiro256StarStar) -> RngSnapshot {
    RngSnapshot::of(generator)
}
