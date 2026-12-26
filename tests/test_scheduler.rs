// Copyright (c) 2026 the Sarita project authors

//! The scheduler step (Swift `SimulationPacer`, virtual-time part) and typed packets (`SimulatedPacket`,
//! `VirtualMesh.transmit`).
//!
//! | Swift test | Rust test |
//! | :--- | :--- |
//! | `SimulationPacerTests.afapExecution` | `steps_take_events_in_order_and_move_the_clock` |
//! | `SimulationPacerTests.liveStimulusInjection` | `an_injected_event_is_stamped_with_the_current_time` |
//! | `SimulationPacerTests.pacerPauseControl` | `a_paused_clock_steps_nothing_until_resumed` |
//! | `SimulationPacerTests.pacedAcceleratedExecution` | `steps_take_events_in_order_and_move_the_clock` covers its virtual outcome; the wall-clock sleep is n/a (pacing lives outside the kernel) |
//! | `VirtualMeshTests.transmitTypedPayload` | `transmit_packages_a_typed_payload_into_a_delivery` |
//! | `VirtualMeshTests.packetDropRate` | `about_the_drop_rate_of_packets_is_lost` |
//! | `VirtualMeshTests.baseLatencyRouting`, `bidirectionalLinkConfiguration`, `partitionAndHeal` | already ported in `test_mesh.rs` (P0) |

use sarita_sim::{
    ForcingOracle, FutureEventList, LinkProperties, PacketIds, RecordingOracle, SimError, SimEvent,
    SimulatedPacket, SimulationClock, TimeSource, Transmission, Undelivered, VirtualMesh,
    VirtualTime, Xoshiro256StarStar, inject_now, step_next,
};

fn secs(s: f64) -> VirtualTime {
    VirtualTime::from_secs_f64(s).expect("valid")
}

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

#[test]
fn steps_take_events_in_order_and_move_the_clock() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(secs(10.0), 0, SimEvent::tagged("EVENT_1"));
    fel.schedule(secs(25.0), 0, SimEvent::tagged("EVENT_2"));
    fel.schedule(ms(50), 0, SimEvent::tagged("QUICK_EVENT"));

    let quick = step_next(&mut clock, &mut fel).expect("step");
    assert_eq!(quick.map(|e| e.payload.tag).as_deref(), Some("QUICK_EVENT"));
    assert_eq!(clock.now(), ms(50));
    let ev1 = step_next(&mut clock, &mut fel).expect("step");
    assert_eq!(ev1.map(|e| e.payload.tag).as_deref(), Some("EVENT_1"));
    assert_eq!(clock.now(), secs(10.0));
    let ev2 = step_next(&mut clock, &mut fel).expect("step");
    assert_eq!(ev2.map(|e| e.payload.tag).as_deref(), Some("EVENT_2"));
    assert_eq!(clock.now(), secs(25.0));
    assert_eq!(step_next(&mut clock, &mut fel), Ok(None));
    assert_eq!(clock.now(), secs(25.0));
}

#[test]
fn an_injected_event_is_stamped_with_the_current_time() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    clock.advance_to(secs(15.5)).expect("forward");
    let live = inject_now(
        &clock,
        &mut fel,
        0,
        SimEvent::new("HUMAN_OPERATOR_OVERRIDE", "User clicked emergency stop"),
    );
    let pending = fel.get(live).expect("pending");
    assert_eq!(pending.time, secs(15.5));
    assert_eq!(pending.payload.tag, "HUMAN_OPERATOR_OVERRIDE");
    let popped = step_next(&mut clock, &mut fel)
        .expect("step")
        .expect("event");
    assert_eq!(popped.id, live);
    assert_eq!(popped.time, secs(15.5));
}

#[test]
fn a_paused_clock_steps_nothing_until_resumed() {
    let mut clock = SimulationClock::new();
    let mut fel = FutureEventList::new();
    fel.schedule(secs(5.0), 0, SimEvent::tagged("EVENT"));
    clock.pause();
    assert_eq!(step_next(&mut clock, &mut fel), Ok(None));
    assert_eq!(clock.now(), VirtualTime::ZERO);
    assert_eq!(fel.len(), 1);
    clock.resume();
    let resumed = step_next(&mut clock, &mut fel).expect("step");
    assert_eq!(resumed.map(|e| e.payload.tag).as_deref(), Some("EVENT"));
    assert_eq!(clock.now(), secs(5.0));
}

#[test]
fn an_event_in_the_past_is_an_error_not_a_rewind() {
    let mut clock = SimulationClock::new();
    clock.advance_to(secs(2.0)).expect("forward");
    let mut fel = FutureEventList::new();
    fel.schedule(secs(1.0), 0, SimEvent::tagged("LATE"));
    assert_eq!(
        step_next(&mut clock, &mut fel),
        Err(SimError::NonMonotonicTime {
            target: secs(1.0).ticks(),
            current: secs(2.0).ticks()
        })
    );
    assert_eq!(clock.now(), secs(2.0));
    assert_eq!(fel.len(), 1);
}

#[test]
fn a_capped_clock_leaves_an_event_past_the_cap_pending() {
    // Swift's pacer clamps the clock to its cap and pops the event anyway, early.
    let mut clock = SimulationClock::with_max_duration(secs(3.0));
    let mut fel = FutureEventList::new();
    fel.schedule(secs(2.0), 0, SimEvent::tagged("IN"));
    fel.schedule(secs(4.0), 0, SimEvent::tagged("PAST_CAP"));
    assert!(step_next(&mut clock, &mut fel).expect("step").is_some());
    assert_eq!(step_next(&mut clock, &mut fel), Ok(None));
    assert_eq!(clock.now(), secs(3.0));
    assert_eq!(fel.len(), 1);
}

/// A source that only reaches half way each time (a live source woken early), to show the step is generic.
struct HalfWay(SimulationClock);

impl TimeSource for HalfWay {
    fn now(&self) -> VirtualTime {
        self.0.now()
    }
    fn advance_to(&mut self, target: VirtualTime) -> Result<VirtualTime, SimError> {
        let now = self.0.now();
        let mid = VirtualTime::from_ticks(now.ticks() + (target.ticks() - now.ticks()).div_ceil(2));
        self.0.advance_to(mid)
    }
}

#[test]
fn a_time_source_that_stops_short_fires_nothing_early() {
    let mut source = HalfWay(SimulationClock::new());
    let mut fel = FutureEventList::new();
    fel.schedule(VirtualTime::from_ticks(4), 0, 'x');
    let mut steps = 0;
    while fel.len() == 1 {
        assert!(step_next(&mut source, &mut fel).expect("step").is_none() || fel.is_empty());
        steps += 1;
    }
    assert_eq!(source.now(), VirtualTime::from_ticks(4));
    assert_eq!(steps, 3, "2, 3, then 4 and fire");
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct OrderPayload {
    symbol: String,
    quantity: u32,
}

#[test]
fn transmit_packages_a_typed_payload_into_a_delivery() {
    let mesh = VirtualMesh::new(LinkProperties::new(ms(15), VirtualTime::ZERO, 0.0));
    let mut rng = Xoshiro256StarStar::new(777);
    let mut ids = PacketIds::new();
    let payload = OrderPayload {
        symbol: "AAPL".into(),
        quantity: 100,
    };
    let packet = ids.packet("Trader", "Exchange", secs(2.0), payload.clone());
    assert_eq!(packet.id, 1);
    let delivery = mesh
        .transmit(packet, &mut rng)
        .expect("route")
        .delivery()
        .expect("delivered");
    assert_eq!(delivery.arrival, ms(2_015));
    assert_eq!(delivery.packet.payload, payload);
    assert_eq!(ids.next_id(), 2);
    let json = serde_json::to_string(&delivery).expect("encode");
    assert_eq!(
        serde_json::from_str::<sarita_sim::ScheduledDelivery<OrderPayload>>(&json).ok(),
        Some(delivery)
    );
}

#[test]
fn transmit_makes_exactly_the_draws_and_choices_of_route() {
    let mut mesh = VirtualMesh::new(LinkProperties::new(
        ms(5),
        VirtualTime::from_micros(300).expect("µs"),
        0.4,
    ));
    mesh.partition(["X".to_owned()], ["Y".to_owned()]);
    let mut via_route = RecordingOracle::seeded(31);
    let mut via_transmit = RecordingOracle::seeded(31);
    for i in 0..200u64 {
        let (from, to) = if i % 7 == 0 { ("X", "Y") } else { ("A", "B") };
        let routed = mesh.route(from, to, ms(i), &mut via_route).expect("route");
        let packet = SimulatedPacket::new(i, from, to, ms(i), i);
        match mesh.transmit(packet, &mut via_transmit).expect("transmit") {
            Transmission::Delivered(d) => assert_eq!(routed.arrival(), Some(d.arrival)),
            Transmission::Undelivered { packet, reason } => {
                assert_eq!(packet.id, i);
                assert_eq!(routed, sarita_sim::Routing::Undelivered(reason));
            }
        }
    }
    assert_eq!(via_route.log(), via_transmit.log());
    assert_eq!(via_route.base(), via_transmit.base());

    // A forced drop is reported with the packet.
    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[1]);
    let lost = mesh
        .transmit(SimulatedPacket::new(9, "A", "B", ms(0), ()), &mut forcing)
        .expect("transmit");
    assert_eq!(
        lost,
        Transmission::Undelivered {
            packet: SimulatedPacket::new(9, "A", "B", ms(0), ()),
            reason: Undelivered::Dropped
        }
    );
}

#[test]
fn about_the_drop_rate_of_packets_is_lost() {
    let mesh = VirtualMesh::new(LinkProperties::new(ms(5), VirtualTime::ZERO, 0.30));
    let mut rng = Xoshiro256StarStar::new(555);
    let dropped = (0..1_000u64)
        .filter(|i| {
            let packet = SimulatedPacket::new(*i, "S", "D", VirtualTime::ZERO, ());
            mesh.transmit(packet, &mut rng)
                .expect("route")
                .delivery()
                .is_none()
        })
        .count();
    assert!((dropped as f64 / 1_000.0 - 0.30).abs() < 0.05, "{dropped}");
}

#[test]
fn a_seeded_run_loop_is_identical_twice() {
    fn run() -> Vec<(u64, String)> {
        let mesh = VirtualMesh::new(LinkProperties::new(
            ms(3),
            VirtualTime::from_micros(500).expect("µs"),
            0.2,
        ));
        let mut rng = Xoshiro256StarStar::new(2026);
        let mut clock = SimulationClock::new();
        let mut fel = FutureEventList::new();
        let mut ids = PacketIds::new();
        for n in 0..5u32 {
            fel.schedule(
                ms(u64::from(n)),
                0,
                ids.packet("A", "B", ms(u64::from(n)), n),
            );
        }
        let mut log = Vec::new();
        while let Some(event) = step_next(&mut clock, &mut fel).expect("step") {
            log.push((
                clock.now().ticks(),
                format!("{}:{}", event.payload.id, event.payload.destination),
            ));
            if event.payload.payload < 40 {
                let (src, dst) = (
                    event.payload.destination.clone(),
                    event.payload.source.clone(),
                );
                let reply = ids.packet(src, dst, clock.now(), event.payload.payload + 5);
                if let Some(d) = mesh.transmit(reply, &mut rng).expect("route").delivery() {
                    fel.schedule(d.arrival, 0, d.packet);
                }
            }
        }
        log
    }
    let first = run();
    assert!(first.len() > 5);
    assert_eq!(first, run());
}
