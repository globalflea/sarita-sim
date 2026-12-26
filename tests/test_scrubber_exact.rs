// Copyright (c) 2026 the Sarita project authors

//! Keyframes hold exact doubles: a captured keyframe's canonical encoding never writes a non-finite double of the
//! built-in snapshot types as JSON `null` (`exact_floats`, the helper), and NaN / ±∞ / subnormal values survive a
//! capture by the scrubber and a JSON round trip bit for bit (Swift `nonFiniteValuesSurviveKeyframing`).

use sarita_sim::exact::same_bits;
use sarita_sim::{
    FutureEventList, ResourceSnapshot, ScrubTargets, SimEvent, SimulationClock, SimulationKeyframe,
    SimulationResource, TimelineScrubber, VirtualTime,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Fails (with the JSON path) if the keyframe's canonical encoding holds a `null` anywhere but the optional fields
/// that are `None` (`rng`, `choice_index`, `hybrid`, `clock.max_duration`), or if a resource integral does not
/// decode to the source's bits. A `null` elsewhere is a double serde wrote without [`sarita_sim::exact`].
fn exact_floats<T: Serialize, H: Serialize>(
    keyframe: &SimulationKeyframe<T, H>,
) -> Result<(), String> {
    let bytes = keyframe.canonical_bytes().map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let allowed = ["/rng", "/choice_index", "/hybrid", "/clock/max_duration"];
    let mut nulls = Vec::new();
    find_nulls(&value, String::new(), &mut nulls);
    nulls.retain(|path| !allowed.contains(&path.as_str()));
    if let Some(path) = nulls.first() {
        return Err(format!("null at {path}"));
    }
    for (id, source) in &keyframe.resources {
        let decoded: ResourceSnapshot = decode(&value["resources"][id])?;
        let pairs = [
            (
                decoded.queue_time_integral_micros,
                source.queue_time_integral_micros,
            ),
            (
                decoded.server_time_integral_micros,
                source.server_time_integral_micros,
            ),
        ];
        if !pairs.iter().all(|(a, b)| same_bits(*a, *b)) {
            return Err(format!("resource {id}: an integral changed bits"));
        }
    }
    Ok(())
}

fn decode<D: DeserializeOwned>(value: &Value) -> Result<D, String> {
    serde_json::from_value(value.clone()).map_err(|e| e.to_string())
}

fn find_nulls(value: &Value, path: String, out: &mut Vec<String>) {
    match value {
        Value::Null => out.push(path),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                find_nulls(item, format!("{path}/{i}"), out);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                find_nulls(item, format!("{path}/{key}"), out);
            }
        }
        _ => {}
    }
}

const AWKWARD: [f64; 6] = [
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::MIN_POSITIVE / 4.0,
    0.1 + 0.2,
    -0.0,
];

#[test]
fn non_finite_values_survive_capture() {
    for value in AWKWARD {
        let mut clock = SimulationClock::new();
        let mut fel = FutureEventList::<SimEvent>::new();
        let mut cpu = SimulationResource::new("CPU_0", 1).unwrap();
        let mut snapshot = cpu.snapshot();
        snapshot.queue_time_integral_micros = value;
        snapshot.server_time_integral_micros = -value;
        cpu.restore(&snapshot).unwrap();
        let mut scrubber = TimelineScrubber::<SimEvent>::new();
        scrubber.register_resource("CPU_0");
        let targets = ScrubTargets::new(&mut clock, &mut fel).with_resource(&mut cpu);
        let keyframe = scrubber
            .capture_keyframe(&targets, None, BTreeMap::new())
            .unwrap();

        assert!(keyframe.is_valid_checksum());
        assert_eq!(scrubber.store().len(), 1);
        assert_eq!(exact_floats(&keyframe), Ok(()), "{value}");
        let text = serde_json::to_string(&keyframe).unwrap();
        let decoded: SimulationKeyframe<SimEvent> = serde_json::from_str(&text).unwrap();
        assert!(decoded.is_valid_checksum());
        let res = &decoded.resources["CPU_0"];
        assert!(same_bits(res.queue_time_integral_micros, value));
        assert!(same_bits(res.server_time_integral_micros, -value));
    }
}

#[test]
fn a_keyframe_with_every_optional_part_set_is_exact() {
    let mut clock = SimulationClock::with_max_duration(VirtualTime::from_secs(9).unwrap());
    let mut fel = FutureEventList::<SimEvent>::new();
    fel.schedule(VirtualTime::from_secs(1).unwrap(), 0, SimEvent::tagged("x"));
    let mut scrubber = TimelineScrubber::<SimEvent>::new();
    let generator = sarita_sim::Xoshiro256StarStar::new(3);
    let keyframe = scrubber
        .capture_keyframe(
            &ScrubTargets::new(&mut clock, &mut fel),
            Some(&generator),
            BTreeMap::new(),
        )
        .unwrap();
    assert_eq!(exact_floats(&keyframe), Ok(()));
}

/// A payload that ignores the rule: a plain `f64`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Careless {
    level: f64,
}

/// The same payload following it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Careful {
    #[serde(with = "sarita_sim::exact")]
    level: f64,
}

#[test]
fn the_helper_catches_a_payload_double_written_as_null() {
    let mut clock = SimulationClock::new();
    let mut careless = FutureEventList::new();
    careless.schedule(VirtualTime::from_ticks(1), 0, Careless { level: f64::NAN });
    let mut scrubber = TimelineScrubber::<Careless>::new();
    let keyframe = scrubber
        .capture_keyframe(
            &ScrubTargets::new(&mut clock, &mut careless),
            None,
            BTreeMap::new(),
        )
        .unwrap();
    assert_eq!(
        exact_floats(&keyframe),
        Err("null at /fel/pending/0/payload/level".into())
    );

    let mut careful = FutureEventList::new();
    careful.schedule(VirtualTime::from_ticks(1), 0, Careful { level: f64::NAN });
    let mut scrubber = TimelineScrubber::<Careful>::new();
    let keyframe = scrubber
        .capture_keyframe(
            &ScrubTargets::new(&mut clock, &mut careful),
            None,
            BTreeMap::new(),
        )
        .unwrap();
    assert_eq!(exact_floats(&keyframe), Ok(()));
}
