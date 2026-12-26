// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! PySim JSON configuration files, feature `serde`.
//! The shape is Swift's: `{"systems": {name: system}}`, each system `type`, `module`, `stores`, `connections`
//! (`[output, target, input]` or `[…, element]`), `inputs` (number, array, array of rows), and for composites
//! `in_ports` / `out_ports` (`type`, `description`, `value`, `connections`) and `subsystems`. Reading follows
//! Swift's casts exactly, lenient where Swift is lenient (a part of the wrong JSON type is ignored where Swift's
//! `as?` ignores it); writing produces Swift's keys, nesting and value types, keys sorted, pretty-printed.
//!
//! Decided where Swift is ambiguous: dictionaries Swift iterates in hash order (`inputs`,
//! `in_ports`, `out_ports`) are read in sorted name order; a connection to a system that is not a sibling is
//! an error on save (Swift drops it); a load builds a new model and replaces the simulation's only on success.

mod load;
mod save;

use serde_json::Value;

use crate::error::DynError;
use crate::registry::Registry;
use crate::sim::Simulation;

/// Swift `asStrictDouble`: a JSON number that is finite; booleans and everything else are not numbers.
pub(crate) fn strict_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|d| d.is_finite())
}

/// Swift's `\(double)` spelling in messages (`nan`, `inf`, `-inf`).
pub(crate) fn swift_display(v: f64) -> String {
    if v.is_nan() {
        "nan".to_string()
    } else if v.is_infinite() {
        if v > 0.0 { "inf".to_string() } else { "-inf".to_string() }
    } else {
        format!("{v:?}")
    }
}

impl Simulation {
    /// The configuration as JSON text (Swift `saveConfig` without the file): every top-level system with its type,
    /// module, stores, connections, inputs and, for composites, ports and subsystems. A non-finite input or port
    /// value, or a connection to a system that is not a sibling, is `InvalidConfiguration`.
    pub fn config_json(&self) -> Result<String, DynError> {
        let value = save::model_config(&self.model)?;
        serde_json::to_string_pretty(&value).map_err(|e| DynError::InvalidConfiguration(e.to_string()))
    }

    /// Writes [`Simulation::config_json`] to `path` (Swift `saveConfig(_:)`).
    pub fn save_config(&self, path: &str) -> Result<(), DynError> {
        let text = self.config_json()?;
        std::fs::write(path, text).map_err(|e| DynError::InvalidConfiguration(format!("{path}: {e}")))
    }

    /// Replaces the model with the one described by `json`, built from `registry`; time and `pre_sim` progress are
    /// reset (Swift `loadConfig` after `removeAllSystems`). On error the simulation is unchanged.
    pub fn load_config_json(&mut self, json: &str, registry: &Registry) -> Result<(), DynError> {
        self.load_named(json, "<string>", registry)
    }

    /// Reads `path` and loads it like [`Simulation::load_config_json`] (Swift `loadConfig(_:registry:)`); an
    /// unreadable file is `FileReadFailed`.
    pub fn load_config(&mut self, path: &str, registry: &Registry) -> Result<(), DynError> {
        let text = std::fs::read_to_string(path).map_err(|_| DynError::FileReadFailed(path.to_string()))?;
        self.load_named(&text, path, registry)
    }

    fn load_named(&mut self, json: &str, source: &str, registry: &Registry) -> Result<(), DynError> {
        let raw: Value = serde_json::from_str(json)
            .map_err(|e| DynError::InvalidConfiguration(format!("{source} is not JSON: {e}")))?;
        let model = load::model_from(&raw, source, registry)?;
        self.model = model;
        self.reset();
        Ok(())
    }
}
