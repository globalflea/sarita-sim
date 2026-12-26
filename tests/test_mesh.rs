// Copyright (c) 2026 the Sarita project authors

use sarita_sim::{
    ChoiceKind, ChoiceOracle, ForcingOracle, LinkProperties, RecordingOracle, Routing, SimError,
    SimulationClock, Undelivered, VirtualMesh, VirtualTime, Xoshiro256StarStar,
};

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

#[test]
fn a_link_without_loss_or_jitter_delivers_after_its_latency_and_makes_no_choice() {
    let mut mesh = VirtualMesh::default();
    mesh.set_bidirectional_link("A", "B", LinkProperties::new(ms(5), VirtualTime::ZERO, 0.0));
    let mut oracle = RecordingOracle::seeded(1);
    let before = oracle.generator().clone();
    assert_eq!(
        mesh.route("A", "B", ms(100), &mut oracle).expect("route"),
        Routing::Delivered(ms(105))
    );
    assert_eq!(
        mesh.route("B", "A", ms(100), &mut oracle)
            .expect("route")
            .arrival(),
        Some(ms(105))
    );
    // An unset link uses the default: 10 ms.
    assert_eq!(
        mesh.route("A", "C", ms(0), &mut oracle).expect("route"),
        Routing::Delivered(ms(10))
    );
    assert!(oracle.log().entries.is_empty());
    assert_eq!(*oracle.generator(), before, "nothing was drawn");
}

#[test]
fn partitions_block_both_directions_until_healed() {
    let mut mesh = VirtualMesh::default();
    mesh.partition(["A".to_owned()], ["B".to_owned(), "C".to_owned()]);
    let mut rng = Xoshiro256StarStar::new(1);
    for (from, to) in [("A", "B"), ("B", "A"), ("C", "A")] {
        assert_eq!(
            mesh.route(from, to, ms(0), &mut rng).expect("route"),
            Routing::Undelivered(Undelivered::Partitioned)
        );
    }
    assert!(!mesh.is_partitioned("B", "C"));
    mesh.heal_partitions();
    assert_eq!(
        mesh.route("A", "B", ms(0), &mut rng).expect("route"),
        Routing::Delivered(ms(10))
    );
}

#[test]
fn a_lossy_link_makes_a_drop_choice_that_can_be_forced() {
    let mut mesh = VirtualMesh::default();
    mesh.set_link("A", "B", LinkProperties::new(ms(5), VirtualTime::ZERO, 0.3));

    let mut natural = RecordingOracle::seeded(11);
    let outcome = mesh.route("A", "B", ms(0), &mut natural).expect("route");
    let log = natural.into_log();
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].point.kind, ChoiceKind::MeshDrop);
    assert_eq!(log.entries[0].point.site, "A->B");
    assert_eq!(
        log.entries[0].outcome == 1,
        outcome == Routing::Undelivered(Undelivered::Dropped)
    );

    let mut dropped = ForcingOracle::with_prefix(Xoshiro256StarStar::new(11), &[1]);
    assert_eq!(
        mesh.route("A", "B", ms(0), &mut dropped).expect("route"),
        Routing::Undelivered(Undelivered::Dropped)
    );
    let mut delivered = ForcingOracle::with_prefix(Xoshiro256StarStar::new(11), &[0]);
    assert_eq!(
        mesh.route("A", "B", ms(0), &mut delivered).expect("route"),
        Routing::Delivered(ms(5))
    );
}

#[test]
fn drop_rates_are_clamped_and_extremes_make_no_choice() {
    assert_eq!(
        LinkProperties::new(ms(1), VirtualTime::ZERO, 7.0).drop_rate(),
        1.0
    );
    assert_eq!(
        LinkProperties::new(ms(1), VirtualTime::ZERO, -1.0).drop_rate(),
        0.0
    );
    assert_eq!(
        LinkProperties::new(ms(1), VirtualTime::ZERO, f64::NAN).drop_rate(),
        0.0
    );

    let mut mesh = VirtualMesh::default();
    mesh.set_link("A", "B", LinkProperties::new(ms(1), VirtualTime::ZERO, 1.0));
    let mut oracle = RecordingOracle::seeded(5);
    assert_eq!(
        mesh.route("A", "B", ms(0), &mut oracle).expect("route"),
        Routing::Undelivered(Undelivered::Dropped)
    );
    assert!(
        oracle.log().entries.is_empty(),
        "a certain drop is not a choice"
    );
}

#[test]
fn jitter_is_seeded_in_whole_microseconds_and_never_makes_a_negative_delay() {
    let mut mesh = VirtualMesh::default();
    mesh.set_link("A", "B", LinkProperties::new(ms(1), ms(5), 0.0));
    let arrivals = |seed: u64| -> Vec<VirtualTime> {
        let mut rng = Xoshiro256StarStar::new(seed);
        (0..200)
            .filter_map(|_| {
                mesh.route("A", "B", ms(50), &mut rng)
                    .expect("route")
                    .arrival()
            })
            .collect()
    };
    let first = arrivals(2026);
    assert_eq!(first.len(), 200);
    assert_eq!(
        first,
        arrivals(2026),
        "the same seed gives the same arrivals"
    );
    assert_ne!(first, arrivals(2027));
    assert!(
        first.iter().all(|at| *at >= ms(50)),
        "a delay is never negative"
    );
    assert!(
        first.iter().any(|at| *at == ms(50)),
        "with jitter five times the latency, some delays clamp to zero"
    );
    assert!(
        first.iter().all(|at| at.ticks() % 1_000 == 0),
        "whole microseconds"
    );
}

#[test]
fn the_clock_only_moves_forward_unless_told_to_seek() {
    let mut clock = SimulationClock::new();
    assert_eq!(clock.advance_to(ms(5)), Ok(ms(5)));
    assert_eq!(clock.advance_to(ms(5)), Ok(ms(5)));
    assert_eq!(
        clock.advance_to(ms(4)),
        Err(SimError::NonMonotonicTime {
            target: 4_000_000,
            current: 5_000_000
        })
    );
    assert_eq!(
        clock.now(),
        ms(5),
        "a refused move leaves the clock unchanged"
    );
    clock.seek(ms(1));
    assert_eq!(clock.now(), ms(1));
}
