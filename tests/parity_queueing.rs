// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: `SimulationResource` and `QueuingMetrics` (fixture `queueing.json`, 4 MB, read
//! once per test binary). Cases: the three `QueuingTheoryTests` scenarios
//! and seeded M/M/1 and M/M/2 runs of 5,000 customers.
//!
//! `queueing_matches_swift` replays every recorded call (requester `k` is `RequesterId(k)`) and compares, exactly,
//! each call's result (`granted`; `next`) and the counts after it, then every stored and derived metric at
//! `metrics_at_us` and both Little's-law checks at the default tolerance. `mmc_drivers_match_swift` also re-runs the
//! seeded M/M/c drivers on a Rust `FutureEventList` and checks they make the same calls and end in the same
//! generator state.
//!
//! Excluded fields: none. (Swift UUIDs become `RequesterId`s numbered by first appearance, as the fixture does.)

mod parity;

use parity::{
    Diff, Fixture, array_at, bool_at, f64_at, field, hex, int_at, str_of, time_at, us_of,
};
use sarita_core::algorithms::Distribution;
use sarita_sim::{
    DEFAULT_LITTLES_LAW_TOLERANCE, FutureEventList, RequesterId, SimulationResource, VirtualTime,
    Xoshiro256StarStar,
};
use serde_json::{Value, json};
use std::sync::OnceLock;

const FAMILY: &str = "queueing";

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| parity::load(FAMILY))
}

fn requester(v: &Value) -> RequesterId {
    RequesterId(u64::try_from(parity::int_of(v)).expect("requester index"))
}

/// Compares every key of `rust` with the same key of `swift` (doubles are hex strings on both sides).
fn same_keys(d: &mut Diff, what: &str, swift: &Value, rust: &Value) {
    for (k, v) in rust.as_object().expect("object") {
        d.eq(format!("{what}{k}"), field(swift, k), v);
    }
}

fn counts(d: &mut Diff, what: &str, call: &Value, r: &SimulationResource) {
    let rust = json!({
        "active_count": r.active_count(), "queue_length": r.queue_length(),
        "total_requests": r.total_requests(), "total_serviced": r.total_serviced(),
        "total_wait_time_us": us_of(r.total_wait_time()),
        "total_service_time_us": us_of(r.total_service_time()),
    });
    same_keys(d, &format!("{what} "), call, &rust);
}

fn metrics(d: &mut Diff, swift: &Value, resource: &mut SimulationResource, at: VirtualTime) {
    let m = match resource.metrics(at) {
        Ok(m) => m,
        Err(e) => return d.fail(format!("metrics: {e}")),
    };
    let tol = DEFAULT_LITTLES_LAW_TOLERANCE;
    let rust = json!({
        "total_arrivals": m.total_arrivals, "total_departures": m.total_departures,
        "total_wait_time_us": us_of(m.total_wait_time),
        "total_service_time_us": us_of(m.total_service_time),
        "queue_time_integral_micros": hex(m.queue_time_integral_micros),
        "server_time_integral_micros": hex(m.server_time_integral_micros),
        "duration_us": us_of(m.duration),
        "arrival_rate": hex(m.arrival_rate()), "departure_rate": hex(m.departure_rate()),
        "average_wait_time_us": us_of(m.average_wait_time()),
        "average_service_time_us": us_of(m.average_service_time()),
        "average_sojourn_time_us": us_of(m.average_sojourn_time()),
        "average_queue_length": hex(m.average_queue_length()),
        "average_server_occupancy": hex(m.average_server_occupancy()),
        "average_system_length": hex(m.average_system_length()),
        "validate_queue_littles_law_default": m.validate_queue_littles_law(tol),
        "validate_system_littles_law_default": m.validate_system_littles_law(tol),
    });
    d.eq("metric count", swift.as_object().map(|o| o.len()), Some(17));
    same_keys(d, "metrics.", swift, &rust);
}

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let capacity = usize::try_from(int_at(case, "capacity")).expect("capacity");
    let mut r = match SimulationResource::new(str_of(case, "resource_id"), capacity) {
        Ok(r) => r,
        Err(e) => return vec![format!("new: {e}")],
    };
    for (i, call) in array_at(case, "calls").iter().enumerate() {
        let who = requester(field(call, "requester"));
        let at = time_at(call, "t_us");
        let what = format!("call {i} ({})", str_of(call, "call"));
        match str_of(call, "call") {
            "request" => match r.request_with_priority(who, int_at(call, "priority"), at) {
                Ok(granted) => d.eq(format!("{what} granted"), bool_at(call, "granted"), granted),
                Err(e) => d.fail(format!("{what}: {e}")),
            },
            "release" => {
                let next = field(call, "next");
                let expected = (!next.is_null()).then(|| requester(next));
                match r.release(who, at) {
                    Ok(got) => d.eq(format!("{what} next"), expected, got),
                    Err(e) => d.fail(format!("{what}: {e}")),
                }
            }
            other => d.fail(format!("{what}: unknown call {other:?}")),
        }
        counts(&mut d, &what, call, &r);
    }
    metrics(
        &mut d,
        field(case, "metrics"),
        &mut r,
        time_at(case, "metrics_at_us"),
    );
    d.done()
}

#[test]
fn queueing_matches_swift() {
    let fixture = fixture();
    assert_eq!(fixture.cases.len(), 5);
    // The scripts are pinned too: a shortened one would compare fewer calls.
    let calls: Vec<usize> = fixture
        .cases
        .iter()
        .map(|c| array_at(c, "calls").len())
        .collect();
    assert_eq!(calls, [3, 4, 40, 10_000, 10_000]);
    parity::compare_all(FAMILY, fixture, compare);
}

/// The M/M/c driver: arrivals at priority 1, departures at priority 0;
/// exponential inter-arrival and service times in seconds, made µs with `VirtualTime.seconds`. Returns the calls it
/// made (inputs only: kind, requester, priority, time) and the generator.
fn run_mmc(case: &Value) -> (Vec<Value>, Xoshiro256StarStar) {
    let customers = usize::try_from(int_at(case, "customers")).expect("customers");
    let (lambda, mu) = (f64_at(case, "lambda"), f64_at(case, "mu"));
    let capacity = usize::try_from(int_at(case, "capacity")).expect("capacity");
    let mut resource =
        SimulationResource::new(str_of(case, "resource_id"), capacity).expect("resource");
    let mut g = Xoshiro256StarStar::new(parity::u64_of(field(case, "seed")));
    let mut fel: FutureEventList<(bool, u64)> = FutureEventList::new();
    let secs = |x: f64| VirtualTime::from_secs_f64(x).expect("sampled time");
    let mut arrived = 1u64;
    fel.schedule(
        secs(Distribution::exponential(lambda, &mut g)),
        1,
        (true, 0),
    );
    let mut calls = Vec::new();
    while let Some(event) = fel.pop() {
        let now = event.time;
        let (is_arrival, customer) = event.payload;
        let call = |kind: &str| json!({"call": kind, "requester": customer, "t_us": us_of(now)});
        if is_arrival {
            if (arrived as usize) < customers {
                let next = now
                    .checked_add(secs(Distribution::exponential(lambda, &mut g)))
                    .expect("time");
                fel.schedule(next, 1, (true, arrived));
                arrived += 1;
            }
            calls.push(call("request"));
            if resource
                .request(RequesterId(customer), now)
                .expect("request")
            {
                let done = now
                    .checked_add(secs(Distribution::exponential(mu, &mut g)))
                    .expect("time");
                fel.schedule(done, 0, (false, customer));
            }
        } else {
            calls.push(call("release"));
            if let Some(next) = resource
                .release(RequesterId(customer), now)
                .expect("release")
            {
                let done = now
                    .checked_add(secs(Distribution::exponential(mu, &mut g)))
                    .expect("time");
                fel.schedule(done, 0, (false, next.get()));
            }
        }
    }
    (calls, g)
}

fn compare_mmc(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let (calls, g) = run_mmc(case);
    let swift = array_at(case, "calls");
    d.eq("call count", swift.len(), calls.len());
    for (i, (s, r)) in swift.iter().zip(&calls).enumerate() {
        let inputs = json!({"call": s["call"], "requester": s["requester"], "t_us": s["t_us"]});
        if inputs != *r {
            d.fail(format!("driver call {i}: swift {inputs}, rust {r}"));
            break;
        }
    }
    d.state("state_after", field(case, "state_after"), &g);
    d.done()
}

#[test]
fn mmc_drivers_match_swift() {
    let mmc: Vec<&Value> = fixture()
        .cases
        .iter()
        .filter(|c| c.get("seed").is_some())
        .collect();
    assert_eq!(mmc.len(), 2);
    for case in mmc {
        let found = compare_mmc(case);
        assert!(found.is_empty(), "{}: {found:?}", str_of(case, "name"));
    }
}

#[test]
fn queueing_comparison_can_fail() {
    let mut case = fixture().cases[0].clone();
    case["metrics"]["average_queue_length"] = Value::String("3fd999999999999b".to_owned());
    let found = compare(&case);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("metrics.average_queue_length"));

    let mut case = fixture().cases[3].clone();
    case["calls"][1]["t_us"] = Value::from(2_370_765);
    assert!(!compare_mmc(&case).is_empty());
}
