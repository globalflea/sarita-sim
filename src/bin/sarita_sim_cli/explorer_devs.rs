// Copyright (c) 2026 the Sarita project authors

//! Gate 1's request/acknowledge model (Swift `ExplorerFixtures.requestAck`, seed 7, drop rate 0.01) on the event
//! list, for `bench-explorer`; the same model as `tests/kernel_fixtures/`. A client sends one request at t = 0
//! over a link that drops packets (10 ms latency); the server answers over a lossless link; without an answer
//! after 1 s the client retries once. A sensor sends a reading every 200 ms from 100 ms over its own lossy link.
//! Invariant: a pending request is answered within 3 s. Runs to 5 s.

use sarita_sim::verification::SimProperty;
use sarita_sim::{
    ChoiceError, ChoiceOracle, DevsExplorationModel, DevsModel, DevsScenario,
    ExplorationProperties, FutureEventList, LinkProperties, Scheduled, SimEvent, VirtualMesh,
    VirtualTime,
};

/// The seed Swift's gate and benchmark explore with.
pub const SEED: u64 = 7;

/// The drop rate of Swift's default fixture.
pub const DROP_RATE: f64 = 0.01;

const MS: u64 = 1_000_000;

/// What the monitor sees.
#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolState {
    pending_since: Option<VirtualTime>,
    now: VirtualTime,
}

/// The model of one run.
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
                let timeout = t.saturating_add(VirtualTime::from_ticks(1_000 * MS));
                fel.schedule(timeout, 0, SimEvent::tagged("TIMEOUT"));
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

fn model() -> DevsExplorationModel<ProtocolModel> {
    let ms = |n: u64| VirtualTime::from_ticks(n * MS);
    let mut mesh = VirtualMesh::new(LinkProperties::new(ms(10), VirtualTime::ZERO, DROP_RATE));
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
    DevsExplorationModel::new(model, fel, ms(5_000))
}

/// The scenario, checked by "answered within 3 s" online.
pub fn request_ack() -> DevsScenario<
    ProtocolModel,
    impl FnMut() -> Result<DevsExplorationModel<ProtocolModel>, ChoiceError>,
> {
    let answered = SimProperty::at_most("answered within 3 s", 3.0, |s: &ProtocolState| {
        s.pending_since
            .map_or(0.0, |since| (s.now - since).as_secs_f64())
    })
    .with_unit("s");
    let properties = ExplorationProperties::invariants(vec![answered]);
    DevsScenario::new("request-ack", properties, || Ok(model()))
}
