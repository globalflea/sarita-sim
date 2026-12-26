// Copyright (c) 2026 the Sarita project authors

//! Swift's `MeshScenario` and `TapOracle`, translated
//! statement by statement: a stochastic DEVS mesh where A, B and C keep sending to their neighbour over links that
//! drop 30 % of packets with 1 ms jitter, think times exponential (λ 100) from the run's generator; `extra_link` adds
//! A→D, first used at 400 ms. KEYFRAME events (priority −1) every 250 ms. Made-up test input, as in Swift.

#![allow(dead_code)]

use sarita_core::algorithms::Distribution;
use sarita_sim::{
    ChoiceError, ChoiceOracle, ChoicePoint, FutureEventList, LinkProperties, Scheduled, SimEvent,
    SimulationClock, VirtualMesh, VirtualTime, Xoshiro256StarStar, is_bernoulli_choice,
};

pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

pub fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

/// The mesh, its event list and clock.
pub struct MeshScenario {
    pub mesh: VirtualMesh,
    pub fel: FutureEventList<SimEvent>,
    pub clock: SimulationClock,
}

impl MeshScenario {
    /// Swift `init(extraLink:until:)`.
    pub fn new(extra_link: bool, until: VirtualTime) -> Self {
        let mesh = VirtualMesh::new(LinkProperties::new(ms(5), ms(1), 0.3));
        let mut fel = FutureEventList::new();
        fel.schedule(VirtualTime::ZERO, 0, SimEvent::new("SEND", "A>B"));
        fel.schedule(ms(1), 0, SimEvent::new("SEND", "B>C"));
        fel.schedule(ms(2), 0, SimEvent::new("SEND", "C>A"));
        if extra_link {
            fel.schedule(ms(400), 0, SimEvent::new("SEND", "A>D"));
        }
        let mut t = ms(250);
        while t <= until {
            fel.schedule(t, -1, SimEvent::tagged("KEYFRAME"));
            t = t.checked_add(ms(250)).expect("in range");
        }
        Self {
            mesh,
            fel,
            clock: SimulationClock::new(),
        }
    }

    /// The scenario up to one second (Swift's default).
    pub fn standard(extra_link: bool) -> Self {
        Self::new(extra_link, ms(1_000))
    }

    /// Swift `handle(_:oracle:mesh:fel:)`: handles one event and returns its trace line.
    pub fn handle(
        event: &Scheduled<SimEvent>,
        oracle: &mut dyn ChoiceOracle,
        mesh: &VirtualMesh,
        fel: &mut FutureEventList<SimEvent>,
    ) -> Result<String, ChoiceError> {
        let t = event.time.as_micros();
        let SimEvent { tag, description } = &event.payload;
        if tag != "SEND" {
            return Ok(format!("{t} {tag} {description}"));
        }
        let ends: Vec<&str> = description.split('>').collect();
        let arrival = mesh.route(ends[0], ends[1], event.time, oracle)?.arrival();
        if let Some(at) = arrival {
            fel.schedule(at, 0, SimEvent::new("RECV", description.clone()));
        }
        let think = Distribution::exponential(100.0, oracle.generator());
        let delay = u64::try_from((think * 1e6).round() as i64 + 1).expect("positive");
        let next = event.time.checked_add(us(delay)).expect("in range");
        fel.schedule(next, 0, SimEvent::new("SEND", description.clone()));
        let arrival = arrival.map_or(-1, |a| i64::try_from(a.as_micros()).expect("fits"));
        Ok(format!("{t} SEND {description} {arrival}"))
    }

    /// Swift `run(until:oracle:)`: every event due up to `until`, in order; the trace lines.
    pub fn run(
        &mut self,
        until: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Vec<String>, ChoiceError> {
        let mut trace = Vec::new();
        while self.fel.peek().is_some_and(|e| e.time <= until) {
            let event = self.fel.pop().expect("peeked");
            self.clock.advance_to(event.time).expect("forward");
            trace.push(Self::handle(&event, oracle, &self.mesh, &mut self.fel)?);
        }
        Ok(trace)
    }

    /// Swift `pending()`: the pending events as `t/priority/sequence tag description`, in order.
    pub fn pending(&self) -> Vec<String> {
        let mut events: Vec<&Scheduled<SimEvent>> = self.fel.iter().collect();
        events.sort_by_key(|e| e.key());
        events
            .iter()
            .map(|e| {
                let (t, p, s) = (e.time.as_micros(), e.priority, e.sequence);
                format!("{t}/{p}/{s} {} {}", e.payload.tag, e.payload.description)
            })
            .collect()
    }
}

/// Swift `TapOracle`: records the generator state just before and after every choice point (the alignment rule).
pub struct TapOracle<B: ChoiceOracle> {
    pub base: B,
    pub before: Vec<(u64, u64, u64, u64)>,
    pub after: Vec<(u64, u64, u64, u64)>,
}

impl<B: ChoiceOracle> TapOracle<B> {
    pub fn new(base: B) -> Self {
        Self {
            base,
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    pub fn state(&mut self) -> (u64, u64, u64, u64) {
        self.base.generator().state()
    }

    fn tap<R>(
        &mut self,
        is_choice: bool,
        body: impl FnOnce(&mut B) -> Result<R, ChoiceError>,
    ) -> Result<R, ChoiceError> {
        if !is_choice {
            return body(&mut self.base);
        }
        let before = self.state();
        self.before.push(before);
        let result = body(&mut self.base)?;
        let after = self.state();
        self.after.push(after);
        Ok(result)
    }
}

impl<B: ChoiceOracle> ChoiceOracle for TapOracle<B> {
    fn choose_bernoulli(&mut self, point: &ChoicePoint, p: f64) -> Result<bool, ChoiceError> {
        self.tap(is_bernoulli_choice(p), |b| b.choose_bernoulli(point, p))
    }

    fn choose(&mut self, point: &ChoicePoint, natural: usize) -> Result<usize, ChoiceError> {
        self.tap(true, |b| b.choose(point, natural))
    }

    fn generator(&mut self) -> &mut Xoshiro256StarStar {
        self.base.generator()
    }

    fn choice_index(&self) -> Option<usize> {
        self.base.choice_index()
    }

    fn reposition(&mut self, index: usize) -> Result<(), ChoiceError> {
        self.base.reposition(index)
    }
}
