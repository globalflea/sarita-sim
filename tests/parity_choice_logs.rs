// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: recorded choice logs (fixture
//! `choice_logs.json`). Three `RecordingOracle` runs: mesh drops, tie-breaks through
//! a `ForcingOracle`, and custom choices interleaved with plain draws through a `ForcingOracle`.
//!
//! Per case, all exact: (1) Rust decodes Swift's `ChoiceLog.encoded()` text; (2) the same scenario recorded in Rust
//! gives Swift's outcomes, generator state after, and a log equal to the decoded one; (3) a `ReplayOracle` of the
//! decoded log, on the same scenario without forcing, gives the same outcomes and generator state and consumes the
//! whole log; (4) `ChoiceLog::encoded_swift_compatible` reproduces Swift's text byte for byte.
//!
//! Excluded fields: none.

mod parity;

use parity::{
    Diff, array_at, f64_at, field, hex, int_at, int_of, state_words, str_of, time_at, us_of,
};
use sarita_sim::{
    ChoiceLog, ChoiceOracle, ChoicePoint, ForcingOracle, FutureEventList, LinkProperties,
    RecordingOracle, ReplayOracle, VirtualMesh, VirtualTime, Xoshiro256StarStar,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FAMILY: &str = "choice_logs";

type Outcomes = Result<Vec<Value>, String>;

fn mesh_drops(case: &Value, oracle: &mut dyn ChoiceOracle) -> Outcomes {
    let link = field(case, "link_a_to_b");
    let mut mesh = VirtualMesh::default();
    mesh.set_link(
        "A",
        "B",
        LinkProperties::new(
            time_at(link, "base_latency_us"),
            time_at(link, "jitter_std_dev_us"),
            f64_at(link, "drop_rate"),
        ),
    );
    let interval = u64::try_from(int_at(case, "send_interval_us")).map_err(|e| e.to_string())?;
    (0..int_at(case, "count") as u64)
        .map(|i| {
            let at = VirtualTime::from_micros(i * interval).map_err(|e| e.to_string())?;
            let routing = mesh
                .route("A", "B", at, oracle)
                .map_err(|e| e.to_string())?;
            Ok(routing
                .arrival()
                .and_then(us_of)
                .map_or(Value::Null, Value::from))
        })
        .collect()
}

fn tie_break(case: &Value, oracle: &mut dyn ChoiceOracle) -> Outcomes {
    let mut fel = FutureEventList::new();
    for e in array_at(case, "events") {
        let priority = i32::try_from(int_at(e, "priority")).map_err(|e| e.to_string())?;
        fel.schedule(time_at(e, "t_us"), priority, str_of(e, "tag").to_owned());
    }
    let mut out = Vec::new();
    while let Some(event) = fel.pop_choosing_ties(oracle).map_err(|e| e.to_string())? {
        out.push(json!({
            "priority": event.priority,
            "sequence_id": event.sequence.to_string(),
            "t_us": us_of(event.time),
            "tag": event.payload,
        }));
    }
    Ok(out)
}

fn custom(_case: &Value, oracle: &mut dyn ChoiceOracle) -> Outcomes {
    let pick = ChoicePoint::custom_with_arity("pick", 3);
    let coin = ChoicePoint::custom("coin");
    let route = ChoicePoint::custom_with_arity("route", 4);
    let run = |oracle: &mut dyn ChoiceOracle| -> Result<Vec<Value>, sarita_sim::ChoiceError> {
        Ok(vec![
            Value::from(oracle.choose(&pick, 1)?),
            Value::from(oracle.choose_bernoulli(&coin, 0.5)?),
            Value::from(hex(oracle.generator().next_f64())),
            Value::from(oracle.choose(&pick, 0)?),
            Value::from(oracle.choose_bernoulli(&coin, 0.25)?),
            Value::from(oracle.choose_bernoulli(&coin, 1.0)?),
            Value::from(hex(oracle.generator().next_f64())),
            Value::from(oracle.choose(&route, 3)?),
        ])
    };
    run(oracle).map_err(|e| e.to_string())
}

fn scenario(case: &Value) -> fn(&Value, &mut dyn ChoiceOracle) -> Outcomes {
    match str_of(case, "name") {
        "mesh drops" => mesh_drops,
        "tie-break" => tie_break,
        "custom" => custom,
        other => panic!("unknown choice-log case {other:?}"),
    }
}

fn forced(case: &Value) -> BTreeMap<usize, usize> {
    case.get("forced")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(k, v)| {
                    (
                        k.parse().expect("index"),
                        usize::try_from(int_of(v)).expect("outcome"),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn outcomes(d: &mut Diff, what: &str, swift: &[Value], rust: &Outcomes) {
    match rust {
        Ok(rust) => {
            d.eq(format!("{what}: outcome count"), swift.len(), rust.len());
            for (i, (s, r)) in swift.iter().zip(rust).enumerate() {
                d.eq(format!("{what}: outcome[{i}]"), s, r);
            }
        }
        Err(e) => d.fail(format!("{what}: {e}")),
    }
}

fn compare(case: &Value) -> Vec<String> {
    let mut d = Diff::default();
    let text = str_of(case, "log");
    let seed = parity::u64_of(field(case, "seed"));
    let swift_outcomes = array_at(case, "outcomes");
    let state_after = parity::state_of(field(case, "state_after"));
    let run = scenario(case);

    // (1) Decode Swift's text.
    let swift_log = match ChoiceLog::decoded(text) {
        Ok(log) => log,
        Err(e) => return vec![format!("cannot decode Swift's log: {e}")],
    };
    d.eq("decoded seed", Some(seed), swift_log.seed);

    // (2) Record the same scenario in Rust.
    let base = ForcingOracle::new(Xoshiro256StarStar::new(seed), forced(case));
    let mut recorder = RecordingOracle::new(base, Some(seed));
    let recorded = run(case, &mut recorder);
    outcomes(&mut d, "recorded", swift_outcomes, &recorded);
    d.eq(
        "recorded state_after",
        state_after,
        state_words(recorder.generator()),
    );
    let log = recorder.into_log();
    d.eq(
        "recorded initial_state",
        swift_log.initial_state,
        log.initial_state,
    );
    d.eq(
        "recorded entry count",
        swift_log.entries.len(),
        log.entries.len(),
    );
    for (i, (s, r)) in swift_log.entries.iter().zip(&log.entries).enumerate() {
        d.eq(format!("recorded entry[{i}]"), s, r);
    }
    d.eq("recorded log", &swift_log, &log);

    // (3) Replay Swift's log.
    match ReplayOracle::new(swift_log.clone()) {
        Ok(mut replay) => {
            let replayed = run(case, &mut replay);
            outcomes(&mut d, "replayed", swift_outcomes, &replayed);
            d.eq(
                "replayed state_after",
                state_after,
                state_words(replay.generator()),
            );
            d.eq("replay consumed the whole log", true, replay.is_complete());
        }
        Err(e) => d.fail(format!("replay: {e}")),
    }

    // (4) Swift's text, byte for byte.
    match log.encoded_swift_compatible() {
        Ok(rust_text) => d.eq("encoded_swift_compatible", text, rust_text.as_str()),
        Err(e) => d.fail(format!("encode: {e}")),
    }
    d.done()
}

#[test]
fn choice_logs_match_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 3);
    parity::compare_all(FAMILY, &fixture, compare);
}

/// Swift omits a nil seed; Rust reads that as `None` and writes it back the same way.
#[test]
fn swift_log_without_seed_round_trips() {
    let fixture = parity::load(FAMILY);
    let text = str_of(&fixture.cases[2], "log");
    let unseeded = text.replace(",\"seed\":13", "");
    assert_ne!(unseeded, text);
    let log = ChoiceLog::decoded(&unseeded).expect("Swift log without seed");
    assert_eq!(log.seed, None);
    assert_eq!(log.encoded_swift_compatible().expect("encode"), unseeded);
    assert!(ChoiceLog::decoded(&log.encoded().expect("encode")).is_ok());
}

#[test]
fn choice_logs_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    let mut case = fixture.cases[2].clone();
    case["outcomes"][1] = Value::Bool(true);
    let found = compare(&case);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("recorded: outcome[1]"));
    assert!(found[1].starts_with("replayed: outcome[1]"));
}
