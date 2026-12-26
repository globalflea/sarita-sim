// Copyright (c) 2026 the Sarita project authors

//! Feature `serde`: configuration files written by Swift's `SimConfigSerializer` (`tests/fixtures/swift_config/`,
//! recorded on macOS by `sarita-sim-cli export-fixtures-config`, see the README there) load in Rust and save again
//! to the same JSON value. Byte equality is reported, not asserted: Swift's `JSONSerialization` spells doubles with
//! 17 significant digits and separates keys with `" : "`, which the Rust writer does not imitate.

#![cfg(feature = "serde")]

use sarita_sim_dynamics::{DynError, Registry, Simulation};
use serde_json::Value;
use std::path::Path;

const CASES: [&str; 3] = ["vanderpol", "composite_ports", "discrete_pid"];

/// The first byte at which `a` and `b` differ, with a little context from each.
fn first_difference(a: &str, b: &str) -> Option<String> {
    let at = a
        .bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .or_else(|| (a.len() != b.len()).then(|| a.len().min(b.len())))?;
    let context = |s: &str| {
        let lo = s.floor_char_boundary(at.saturating_sub(20));
        let hi = s.ceil_char_boundary((at + 20).min(s.len()));
        format!("{:?}", &s[lo..hi])
    };
    Some(format!("byte {at}: swift {} / rust {}", context(a), context(b)))
}

#[test]
fn swift_config_files_load_and_save_to_the_same_json() -> Result<(), DynError> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/swift_config");
    for name in CASES {
        let path = dir.join(format!("{name}.json"));
        let swift =
            std::fs::read_to_string(&path).map_err(|e| DynError::FileReadFailed(format!("{}: {e}", path.display())))?;
        let mut sim = Simulation::new();
        sim.load_config(&path.to_string_lossy(), &Registry::built_in())?;
        let rust = sim.config_json()?;

        let parsed =
            |text: &str| serde_json::from_str::<Value>(text).map_err(|e| DynError::InvalidConfiguration(e.to_string()));
        assert_eq!(parsed(&rust)?, parsed(&swift)?, "{name}: same JSON value");

        match first_difference(&swift, &rust) {
            None => println!("{name}: bytes equal"),
            Some(diff) => println!("{name}: bytes differ at {diff}"),
        }
    }
    Ok(())
}
