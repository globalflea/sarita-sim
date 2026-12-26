// Copyright (c) 2026 the Sarita project authors

//! The jitter threshold and the `LinkProperties`-level routing entry point.

use sarita_sim::{
    ChoiceKind, ChoiceOracle, LinkProperties, RecordingOracle, Routing, Undelivered, VirtualMesh,
    VirtualTime, Xoshiro256StarStar,
};

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

/// How many `next_u64` draws turn `before` into `after` (up to 16).
fn draws_between(before: &Xoshiro256StarStar, after: &Xoshiro256StarStar) -> Option<usize> {
    let mut probe = before.clone();
    for n in 0..=16 {
        if probe == *after {
            return Some(n);
        }
        probe.next_u64();
    }
    None
}

fn draws_for_jitter(jitter_nanos: u64) -> Option<usize> {
    let link = LinkProperties::new(ms(5), VirtualTime::from_ticks(jitter_nanos), 0.0);
    let mut rng = Xoshiro256StarStar::new(7);
    let before = rng.clone();
    link.route("A", "B", ms(0), &mut rng).expect("route");
    draws_between(&before, &rng)
}

#[test]
fn a_sub_microsecond_jitter_deviation_consumes_no_draws() {
    assert_eq!(draws_for_jitter(999), Some(0));
    let link = LinkProperties::new(ms(5), VirtualTime::from_ticks(999), 0.0);
    let mut rng = Xoshiro256StarStar::new(7);
    assert_eq!(
        link.route("A", "B", ms(1), &mut rng).expect("route"),
        Routing::Delivered(ms(6))
    );
}

#[test]
fn a_one_microsecond_jitter_deviation_consumes_two_draws() {
    assert_eq!(draws_for_jitter(1_000), Some(2));
}

#[test]
fn link_route_matches_mesh_route_draw_for_draw() {
    let link = LinkProperties::new(ms(5), VirtualTime::from_micros(800).expect("in range"), 0.3);
    let mut mesh = VirtualMesh::default();
    mesh.set_link("A", "B", link);
    let mut via_mesh = RecordingOracle::seeded(11);
    let mut via_link = RecordingOracle::seeded(11);
    for i in 0..50 {
        let sent = ms(i);
        assert_eq!(
            mesh.route("A", "B", sent, &mut via_mesh).expect("route"),
            link.route("A", "B", sent, &mut via_link).expect("route")
        );
    }
    assert_eq!(via_mesh.log(), via_link.log());
    assert_eq!(*via_mesh.generator(), *via_link.generator());
    let entry = &via_link.log().entries[0];
    assert_eq!(entry.point.kind, ChoiceKind::MeshDrop);
    assert_eq!(entry.point.site, "A->B");
}

#[test]
fn a_certain_drop_makes_no_choice() {
    let link = LinkProperties::new(ms(5), VirtualTime::ZERO, 1.0);
    let mut oracle = RecordingOracle::seeded(3);
    assert_eq!(
        link.route("A", "B", ms(0), &mut oracle).expect("route"),
        Routing::Undelivered(Undelivered::Dropped)
    );
    assert!(oracle.log().entries.is_empty());
}
