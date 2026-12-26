// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: mesh routing (fixture
//! `mesh.json`). Swift `VirtualMeshTopology.route(from:to:sentAt:prng:)` with link `A->B` set, every other link the
//! default, an optional partition; send `i` at `i * send_interval_us` over `sends[i % sends.count]`. Compared:
//! every arrival (µs, or null for dropped / partitioned) and the generator state after the run.
//!
//! Excluded fields: none. Rust also tells a drop from a partition (`Routing::Undelivered`); Swift's `nil` covers
//! both, so only "no arrival" is compared.

mod parity;

use parity::{Diff, array_at, f64_at, field, int_at, opt_time_of, time_at, us_of};
use sarita_sim::{LinkProperties, VirtualMesh, VirtualTime, Xoshiro256StarStar};
use serde_json::Value;

const FAMILY: &str = "mesh";

fn link(v: &Value) -> LinkProperties {
    LinkProperties::new(
        time_at(v, "base_latency_us"),
        time_at(v, "jitter_std_dev_us"),
        f64_at(v, "drop_rate"),
    )
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("names")
        .iter()
        .map(|s| s.as_str().expect("name").to_owned())
        .collect()
}

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let mut mesh = VirtualMesh::new(link(field(case, "default_link")));
    mesh.set_link("A", "B", link(field(case, "link_a_to_b")));
    let partition = field(case, "partition");
    if !partition.is_null() {
        mesh.partition(
            names(field(partition, "group_a")),
            names(field(partition, "group_b")),
        );
    }
    let sends: Vec<Vec<String>> = array_at(case, "sends").iter().map(names).collect();
    let interval = u64::try_from(int_at(case, "send_interval_us")).expect("interval");
    let count = usize::try_from(int_at(case, "count")).expect("count");
    let arrivals = array_at(case, "arrivals_us");
    d.eq("arrivals.len() vs count", count, arrivals.len());

    let mut g = Xoshiro256StarStar::new(parity::u64_of(field(case, "seed")));
    for (i, expected) in arrivals.iter().enumerate() {
        let pair = &sends[i % sends.len()];
        let at = VirtualTime::from_micros(i as u64 * interval).expect("send time");
        match mesh.route(&pair[0], &pair[1], at, &mut g) {
            Ok(routing) => {
                let got = routing.arrival();
                if got.is_some_and(|t| us_of(t).is_none()) {
                    d.fail(format!("arrival[{i}] {got:?} is not a whole µs"));
                }
                d.eq(
                    format!("arrival[{i}] ({}->{})", pair[0], pair[1]),
                    opt_time_of(expected),
                    got,
                );
            }
            Err(e) => d.fail(format!("route {i}: {e}")),
        }
    }
    d.state("state_after", field(case, "state_after"), &g);
    d.done()
}

#[test]
fn mesh_routes_match_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 8);
    parity::compare_all(FAMILY, &fixture, compare);
}

#[test]
fn mesh_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    let mut case = fixture.cases[2].clone();
    let t = case["arrivals_us"][7].as_i64().expect("delivered");
    case["arrivals_us"][7] = Value::from(t + 1);
    let found = compare(&case);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("arrival[7]"));
}
