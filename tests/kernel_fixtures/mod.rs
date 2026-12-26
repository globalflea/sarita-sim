// Copyright (c) 2026 the Sarita project authors

//! Made-up models on the event list for the kernel exploration gates: the Swift reference's
//! `ExplorerFixtures.requestAck` and the file model of `ExplorerKernelGateTests` (its non-hybrid fixtures).

#![allow(dead_code)]

use sarita_sim::verification::SimProperty;
use sarita_sim::{
    ChoiceError, ChoiceOracle, DevsExplorationModel, DevsModel, DevsScenario,
    ExplorationProperties, FutureEventList, LinkProperties, Scheduled, SimEvent, VirtualMesh,
    VirtualTime,
};

pub fn ms(ms: u64) -> VirtualTime {
    VirtualTime::from_millis(ms).expect("small time")
}

pub fn secs(s: u64) -> VirtualTime {
    VirtualTime::from_secs(s).expect("small time")
}

/// What the request/acknowledge monitor sees.
#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolState {
    /// When the open request was first sent, or `None` when none is pending.
    pub pending_since: Option<VirtualTime>,
    pub now: VirtualTime,
}

/// The request/acknowledge model (one per run).
pub struct ProtocolModel {
    mesh: VirtualMesh,
    pending_since: Option<VirtualTime>,
    retries: u32,
    now: VirtualTime,
}

impl DevsModel for ProtocolModel {
    type Payload = SimEvent;
    type State = ProtocolState;
    type Error = ChoiceError;

    fn handle(
        &mut self,
        event: &Scheduled<SimEvent>,
        fel: &mut FutureEventList<SimEvent>,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<(), ChoiceError> {
        let t = event.time;
        self.now = t;
        match event.payload.tag.as_str() {
            "REQUEST" | "RETRY" => {
                self.pending_since.get_or_insert(t);
                if let Some(arrival) = self.mesh.route("client", "server", t, oracle)?.arrival() {
                    fel.schedule(arrival, 0, SimEvent::tagged("AT_SERVER"));
                }
                fel.schedule(t.saturating_add(secs(1)), 0, SimEvent::tagged("TIMEOUT"));
            }
            "AT_SERVER" => {
                if let Some(arrival) = self.mesh.route("server", "client", t, oracle)?.arrival() {
                    fel.schedule(arrival, 0, SimEvent::tagged("ANSWER"));
                }
            }
            "ANSWER" => self.pending_since = None,
            "TIMEOUT" => {
                if self.pending_since.is_some() && self.retries < 1 {
                    self.retries += 1;
                    fel.schedule(t, 1, SimEvent::tagged("RETRY"));
                }
            }
            "READING" => {
                self.mesh.route("sensor", "server", t, oracle)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn project(&self) -> ProtocolState {
        ProtocolState {
            pending_since: self.pending_since,
            now: self.now,
        }
    }
}

/// Invariant of gate 1: a pending request is answered within 3 s.
pub fn answered_within_3_s() -> SimProperty<ProtocolState> {
    SimProperty::at_most("answered within 3 s", 3.0, |s: &ProtocolState| {
        s.pending_since
            .map_or(0.0, |since| (s.now - since).as_secs_f64())
    })
    .with_unit("s")
}

/// A fresh request/acknowledge model: a client sends one request at t = 0 over a link that drops with `drop_rate`
/// (10 ms latency); the server answers over a lossless link; without an answer after 1 s the client retries once.
/// A sensor sends a reading every 200 ms from 100 ms over its own lossy link. Runs to 5 s.
pub fn request_ack_model(drop_rate: f64) -> DevsExplorationModel<ProtocolModel> {
    let mut mesh = VirtualMesh::new(LinkProperties::new(ms(10), VirtualTime::ZERO, drop_rate));
    mesh.set_link(
        "server",
        "client",
        LinkProperties::new(ms(10), VirtualTime::ZERO, 0.0),
    );
    let mut fel = FutureEventList::new();
    fel.schedule(VirtualTime::ZERO, 0, SimEvent::tagged("REQUEST"));
    for k in 0..25 {
        fel.schedule(ms(100 + 200 * k), 0, SimEvent::tagged("READING"));
    }
    let model = ProtocolModel {
        mesh,
        pending_since: None,
        retries: 0,
        now: VirtualTime::ZERO,
    };
    DevsExplorationModel::new(model, fel, secs(5))
}

/// Swift's `ExplorerFixtures.requestAck(seed: 7, dropRate:)`: the model checked by `answered_within_3_s` online.
/// The seed goes to the explorer (`ScheduleExplorer::new(strategy, 7)`).
pub fn request_ack(
    drop_rate: f64,
) -> DevsScenario<
    ProtocolModel,
    impl FnMut() -> Result<DevsExplorationModel<ProtocolModel>, ChoiceError>,
> {
    let properties = ExplorationProperties::invariants(vec![answered_within_3_s()]);
    DevsScenario::new("request-ack", properties, move || {
        Ok(request_ack_model(drop_rate))
    })
}

/// A file opened and written at the same instant: writing before opening is the bug. Two pings over a lossy link
/// give the search other decisions.
pub struct FileModel {
    mesh: VirtualMesh,
    is_open: bool,
    writes_while_closed: u32,
}

impl DevsModel for FileModel {
    type Payload = SimEvent;
    type State = u32;
    type Error = ChoiceError;

    fn handle(
        &mut self,
        event: &Scheduled<SimEvent>,
        _fel: &mut FutureEventList<SimEvent>,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<(), ChoiceError> {
        match event.payload.tag.as_str() {
            "PING" => {
                self.mesh.route("a", "b", event.time, oracle)?;
            }
            "OPEN" => self.is_open = true,
            "WRITE" if !self.is_open => self.writes_while_closed += 1,
            _ => {}
        }
        Ok(())
    }

    fn project(&self) -> u32 {
        self.writes_while_closed
    }
}

/// Gate 5's model: OPEN, LOG and WRITE scheduled in that order for t = 1 s, all priority 0, so FIFO pops OPEN
/// first; pings at 0.2 s and 0.4 s over a link dropping 10 % (1 ms latency). Runs to 2 s.
pub fn file_model(choosing_ties: bool) -> DevsExplorationModel<FileModel> {
    let mut fel = FutureEventList::new();
    for tag in ["OPEN", "LOG", "WRITE"] {
        fel.schedule(secs(1), 0, SimEvent::tagged(tag));
    }
    for t in [200, 400] {
        fel.schedule(ms(t), 0, SimEvent::tagged("PING"));
    }
    let model = FileModel {
        mesh: VirtualMesh::new(LinkProperties::new(ms(1), VirtualTime::ZERO, 0.1)),
        is_open: false,
        writes_while_closed: 0,
    };
    let mut built = DevsExplorationModel::new(model, fel, secs(2));
    built.choosing_ties = choosing_ties;
    built
}

/// Gate 5's scenario (Swift `fileScenario(choosingTies:)`, seed 2 on the explorer): no write to a closed file.
pub fn file_scenario(
    choosing_ties: bool,
) -> DevsScenario<FileModel, impl FnMut() -> Result<DevsExplorationModel<FileModel>, ChoiceError>> {
    let no_blind_write = SimProperty::boolean("no write before open", |s: &u32| *s == 0);
    let properties = ExplorationProperties::invariants(vec![no_blind_write]);
    DevsScenario::new("open-write", properties, move || {
        Ok(file_model(choosing_ties))
    })
}
