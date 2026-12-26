// Copyright (c) 2026 the Sarita project authors

//! Swift `VirtualMeshTopologyTests`. Swift's `VirtualMesh` is an actor, so synchronous code (a hybrid handler) routes
//! through a `VirtualMeshTopology` value snapshot of it. Rust's `VirtualMesh` is already a plain value with a
//! synchronous `route(&self, …)`: a clone is the snapshot, and a handler routes with
//! `mesh.route(from, to, ctx.time(), ctx.oracle())`.
//!
//! | Swift test (VirtualMeshTopologyTests) | Rust test |
//! | :--- | :--- |
//! | `snapshotMatchesMesh` | `snapshot_matches_mesh` |
//! | `snapshotIsAValue` | `snapshot_is_a_value` |
//! | `hybridContextRoutes` | n/a: `HybridContext` has no `route`; the handler calls the mesh's own `route` with `ctx.oracle()`, which `snapshot_matches_mesh` covers |
//! | `routeWithoutOracle` | n/a: a `HybridContext` always holds an oracle (`noOracle` cannot arise) |

use sarita_sim::{
    ChoiceError, LinkProperties, RecordingOracle, VirtualMesh, VirtualTime, Xoshiro256StarStar,
};
use std::collections::BTreeSet;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("in range")
}

/// Swift's made-up mesh: a lossy jittery default link, a lossless link, an always-dropping link and a partition.
fn configured() -> VirtualMesh {
    let mut mesh = VirtualMesh::new(LinkProperties::new(ms(5), ms(1), 0.3));
    mesh.set_link("a", "c", LinkProperties::new(ms(2), VirtualTime::ZERO, 0.0));
    mesh.set_link("c", "a", LinkProperties::new(ms(9), VirtualTime::ZERO, 1.0));
    mesh.partition(["x".to_owned()], ["a".to_owned()]);
    mesh
}

const PAIRS: [(&str, &str); 6] = [
    ("a", "b"),
    ("a", "c"),
    ("c", "a"),
    ("x", "a"),
    ("b", "a"),
    ("c", "b"),
];

#[test]
fn snapshot_matches_mesh() -> Result<(), ChoiceError> {
    let mesh = configured();
    let topology = mesh.clone();
    let (mut via_mesh, mut via_topology) = (RecordingOracle::seeded(5), RecordingOracle::seeded(5));
    let (mut plain_mesh, mut plain_topology) =
        (Xoshiro256StarStar::new(5), Xoshiro256StarStar::new(5));
    for i in 0..300u64 {
        let (s, d) = PAIRS[(i % 6) as usize];
        let t = ms(i);
        let a = mesh.route(s, d, t, &mut via_mesh)?;
        assert_eq!(topology.route(s, d, t, &mut via_topology)?, a);
        let b = mesh.route(s, d, t, &mut plain_mesh)?;
        assert_eq!(topology.route(s, d, t, &mut plain_topology)?, b);
    }
    assert_eq!(via_topology.log(), via_mesh.log());
    assert_eq!(via_topology.base().state(), via_mesh.base().state());
    assert_eq!(plain_topology.state(), plain_mesh.state());
    // Only the lossy default link makes choices: partitions and drop rates 0 or 1 do not.
    let sites: BTreeSet<&str> = via_mesh
        .log()
        .entries
        .iter()
        .map(|e| e.point.site.as_str())
        .collect();
    assert_eq!(sites, BTreeSet::from(["a->b", "b->a", "c->b"]));
    Ok(())
}

#[test]
fn snapshot_is_a_value() {
    let mut mesh = configured();
    let before = mesh.clone();
    mesh.heal_partitions();
    assert!(before.is_partitioned("x", "a"));
    assert!(!mesh.is_partitioned("x", "a"));
    assert_ne!(mesh, before);
}
