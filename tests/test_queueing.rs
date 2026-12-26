// Copyright (c) 2026 the Sarita project authors

//! `SimulationResource` and `QueuingMetrics`: the Swift reference's queueing tests, the resource part of its
//! checkpoint hardening tests, and the misuse Swift ignores or traps on.
//!
//! | Swift test (file)                                                   | Rust test                                   |
//! | :------------------------------------------------------------------ | :------------------------------------------ |
//! | `singleServerLifecycle` (QueuingTheoryTests)                        | `single_server_lifecycle`                   |
//! | `priorityPreemption` (QueuingTheoryTests)                           | `priority_queue_grants_higher_priority_first` |
//! | `littlesLawVerification` (QueuingTheoryTests)                       | `littles_law_on_a_deterministic_queue`      |
//! | `nonFiniteValuesSurviveKeyframing`, resource part (CheckpointHardeningTests) | `resource_snapshot_json_is_exact`  |
//!
//! The keyframe part of `nonFiniteValuesSurviveKeyframing` is in `tests/test_keyframe.rs`.

use sarita_sim::exact::same_bits;
use sarita_sim::{
    DEFAULT_LITTLES_LAW_TOLERANCE, FutureEventList, RequesterId, ResourceError, ResourceSnapshot,
    SimulationClock, SimulationResource, VirtualTime, step_next,
};

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_ticks(n * 1_000_000)
}

fn secs(s: f64) -> VirtualTime {
    VirtualTime::from_secs_f64(s).unwrap()
}

#[test]
fn single_server_lifecycle() {
    let mut server = SimulationResource::new("cpu_0", 1).unwrap();
    let (a, b) = (RequesterId(1), RequesterId(2));

    assert!(server.request(a, secs(1.0)).unwrap());
    assert_eq!((server.active_count(), server.queue_length()), (1, 0));

    assert!(!server.request(b, secs(1.2)).unwrap());
    assert_eq!((server.active_count(), server.queue_length()), (1, 1));

    assert_eq!(server.release(a, secs(2.0)).unwrap(), Some(b));
    assert_eq!((server.active_count(), server.queue_length()), (1, 0));

    let metrics = server.metrics(secs(2.0)).unwrap();
    assert_eq!(metrics.total_wait_time, ms(800));
}

#[test]
fn priority_queue_grants_higher_priority_first() {
    let mut server = SimulationResource::new("gpu_0", 1).unwrap();
    let (holder, low, high) = (RequesterId(1), RequesterId(2), RequesterId(3));
    server.request(holder, secs(0.0)).unwrap();
    server.request_with_priority(low, 10, secs(0.5)).unwrap();
    server.request_with_priority(high, 0, secs(1.0)).unwrap();
    assert_eq!(server.queue_length(), 2);
    assert_eq!(server.release(holder, secs(2.0)).unwrap(), Some(high));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Arrival(RequesterId),
    Done(RequesterId),
}

/// Swift's loop sorts its event array by time before each removal (stably), so an arrival and a completion at
/// the same time keep insertion order; the FEL with one priority does the same.
#[test]
fn littles_law_on_a_deterministic_queue() {
    let mut server = SimulationResource::new("disk_io", 1).unwrap();
    let mut fel = FutureEventList::new();
    let mut clock = SimulationClock::new();
    let service = ms(600);
    for i in 0..20u64 {
        fel.schedule(ms(500 * i), 0, Job::Arrival(RequesterId(i)));
    }
    while let Some(event) = step_next(&mut clock, &mut fel).unwrap() {
        let now = event.time;
        match event.payload {
            Job::Arrival(id) => {
                if server.request(id, now).unwrap() {
                    fel.schedule(now.checked_add(service).unwrap(), 0, Job::Done(id));
                }
            }
            Job::Done(id) => {
                if let Some(next) = server.release(id, now).unwrap() {
                    fel.schedule(now.checked_add(service).unwrap(), 0, Job::Done(next));
                }
            }
        }
    }
    let metrics = server.metrics(clock.now()).unwrap();
    assert_eq!(metrics.total_arrivals, 20);
    assert_eq!(metrics.total_departures, 20);
    assert!(metrics.arrival_rate() > 0.0);
    assert!(metrics.departure_rate() > 0.0);
    assert!(metrics.validate_system_littles_law(DEFAULT_LITTLES_LAW_TOLERANCE));
    // Sample-path identities (exact: whole-µs times, integers far below 2^53).
    assert_eq!(
        metrics.server_time_integral_micros,
        metrics.total_service_time.as_micros() as f64
    );
    assert_eq!(
        metrics.queue_time_integral_micros,
        metrics.total_wait_time.as_micros() as f64
    );
    assert_eq!(metrics.total_service_time, ms(12_000));
    assert!(metrics.validate_queue_littles_law(DEFAULT_LITTLES_LAW_TOLERANCE));
}

#[test]
fn derived_metrics_follow_swift_formulas() {
    let mut server = SimulationResource::new("r", 2).unwrap();
    for i in 1..=3 {
        server.request(RequesterId(i), secs(1.0)).unwrap();
    }
    server.release(RequesterId(1), secs(2.0)).unwrap();
    server.release(RequesterId(2), secs(3.0)).unwrap();
    server.release(RequesterId(3), secs(4.0)).unwrap();
    let m = server.metrics(secs(4.0)).unwrap();
    assert_eq!(m.arrival_rate(), 3.0 / 4.0);
    assert_eq!(m.departure_rate(), 3.0 / 4.0);
    // Waits: requester 3 waited 1 s. Services: 1 + 2 + 2 = 5 s.
    assert_eq!(
        m.average_wait_time(),
        VirtualTime::from_micros(333_333).unwrap()
    );
    assert_eq!(
        m.average_service_time(),
        VirtualTime::from_micros(1_666_666).unwrap()
    );
    assert_eq!(
        m.average_sojourn_time(),
        VirtualTime::from_micros(1_999_999).unwrap()
    );
    assert_eq!(m.average_queue_length(), 1e6 / 4e6);
    assert_eq!(m.average_server_occupancy(), 5e6 / 4e6);
    assert_eq!(m.average_system_length(), 0.25 + 1.25);
    assert_eq!(server.utilisation(), 0.0);
    let empty = SimulationResource::new("e", 1)
        .unwrap()
        .metrics(VirtualTime::ZERO)
        .unwrap();
    assert_eq!(empty.arrival_rate(), 0.0);
    assert_eq!(empty.average_queue_length(), 0.0);
    assert_eq!(empty.average_wait_time(), VirtualTime::ZERO);
    assert!(empty.validate_queue_littles_law(0.0));
    assert!(empty.validate_system_littles_law(0.0));
}

#[test]
fn equal_priorities_are_first_come_first_served() {
    let mut server = SimulationResource::new("r", 1).unwrap();
    server.request(RequesterId(100), ms(0)).unwrap();
    // Same arrival time and priority: order of asking; then a later arrival with a better priority jumps ahead.
    for id in [5, 3, 9] {
        server
            .request_with_priority(RequesterId(id), 1, ms(10))
            .unwrap();
    }
    server
        .request_with_priority(RequesterId(7), 0, ms(20))
        .unwrap();
    server
        .request_with_priority(RequesterId(8), 1, ms(20))
        .unwrap();
    let order: Vec<u64> = server.waiting().map(RequesterId::get).collect();
    assert_eq!(order, vec![7, 5, 3, 9, 8]);
    let mut granted = Vec::new();
    let mut holder = RequesterId(100);
    let mut t = 30;
    while let Some(next) = server.release(holder, ms(t)).unwrap() {
        granted.push(next.get());
        holder = next;
        t += 10;
    }
    assert_eq!(granted, order);
}

#[test]
fn misuse_is_a_typed_error_and_changes_nothing() {
    assert_eq!(
        SimulationResource::new("z", 0).unwrap_err(),
        ResourceError::ZeroCapacity
    );
    let mut server = SimulationResource::new("r", 1).unwrap();
    server.request(RequesterId(1), ms(10)).unwrap();
    server.request(RequesterId(2), ms(10)).unwrap();
    let before = server.clone();

    assert_eq!(
        server.request(RequesterId(3), ms(5)),
        Err(ResourceError::NonMonotonicTime {
            target: ms(5).ticks(),
            current: ms(10).ticks()
        })
    );
    assert_eq!(
        server.request(RequesterId(1), ms(20)),
        Err(ResourceError::AlreadyPresent(RequesterId(1)))
    );
    assert_eq!(
        server.request(RequesterId(2), ms(20)),
        Err(ResourceError::AlreadyPresent(RequesterId(2)))
    );
    assert_eq!(
        server.release(RequesterId(2), ms(20)),
        Err(ResourceError::NotHolder(RequesterId(2)))
    );
    assert_eq!(
        server.release(RequesterId(9), ms(20)),
        Err(ResourceError::NotHolder(RequesterId(9)))
    );
    assert!(matches!(
        server.release(RequesterId(1), ms(1)),
        Err(ResourceError::NonMonotonicTime { .. })
    ));
    assert!(matches!(
        server.metrics(ms(1)),
        Err(ResourceError::NonMonotonicTime { .. })
    ));
    assert_eq!(server, before);
}

#[test]
fn sub_microsecond_times_integrate_fractional_microseconds() {
    let mut server = SimulationResource::new("r", 1).unwrap();
    server.request(RequesterId(1), VirtualTime::ZERO).unwrap();
    let m = server.metrics(VirtualTime::from_ticks(1_500)).unwrap();
    assert_eq!(m.server_time_integral_micros, 1.5);
    assert_eq!(m.average_server_occupancy(), 1.0);
}

/// Swift's awkward values: NaN, ±∞, the smallest subnormal, 0.1 + 0.2; plus −0.0 and a NaN with a payload.
#[test]
fn resource_snapshot_json_is_exact() {
    let values = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::from_bits(1),
        0.1 + 0.2,
        -0.0,
        f64::from_bits(0x7FF8_0000_DEAD_BEEF),
    ];
    for value in values {
        let mut resource = SimulationResource::new("CPU_0", 1).unwrap();
        let mut snap = resource.snapshot();
        snap.queue_time_integral_micros = value;
        snap.server_time_integral_micros = -value;
        resource.restore(&snap).unwrap();
        let json = serde_json::to_string(&resource.snapshot()).unwrap();
        let decoded: ResourceSnapshot = serde_json::from_str(&json).unwrap();
        assert!(same_bits(decoded.queue_time_integral_micros, value));
        assert!(same_bits(decoded.server_time_integral_micros, -value));
        let restored = SimulationResource::from_snapshot(&decoded).unwrap();
        assert!(same_bits(restored.queue_time_integral_micros(), value));
    }
}

#[test]
fn restore_rejects_foreign_and_inconsistent_snapshots() {
    let mut server = SimulationResource::new("r", 1).unwrap();
    server.request(RequesterId(1), ms(1)).unwrap();
    server.request(RequesterId(2), ms(2)).unwrap();
    let good = server.snapshot();
    let mut other = SimulationResource::new("other", 1).unwrap();
    assert!(matches!(
        other.restore(&good),
        Err(ResourceError::InvalidSnapshot(_))
    ));

    let mut target = SimulationResource::new("r", 1).unwrap();
    let mutations: Vec<fn(&mut ResourceSnapshot)> = vec![
        |s| s.capacity = 2,
        |s| s.wait_queue[0].requester = RequesterId(1),
        |s| s.total_requests = 3,
        |s| s.active_holders.clear(),
        |s| s.active_holders[0].service_start = ms(99),
        |s| s.wait_queue[0].arrival = ms(99),
    ];
    for mutate in mutations {
        let mut bad = good.clone();
        mutate(&mut bad);
        let before = target.clone();
        assert!(target.restore(&bad).is_err(), "{bad:?}");
        assert_eq!(target, before);
    }
    target.restore(&good).unwrap();
    assert_eq!(target.snapshot(), good);
}
