// Copyright (c) 2026 the Sarita project authors

//! Exact state capture and restore without reset, in
//! Swift's keyed layout: per `/`-separated path, each variable set as `scalars` / `vectors` / `matrices` by name, the
//! parameters by kind, the watchers, the store position and the next discrete update. Every `f64` is held as its
//! IEEE-754 bit pattern ([`ExactF64`], Swift `SimExactDouble`), so NaN payloads, ±∞, −0 and subnormals round-trip.
//! With the `serde` feature the types serialise in Swift's `Codable` spelling, so a Swift-written keyframe decodes
//! here and the other way round. Capture and restore are in `capture.rs`.

mod capture;

use std::collections::BTreeMap;

/// An `f64` held as its bit pattern; equality is bitwise (Swift `SimExactDouble`, coded as the `UInt64`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(transparent))]
pub struct ExactF64(pub u64);

impl ExactF64 {
    /// The exact representation of `v`.
    pub fn new(v: f64) -> Self {
        Self(v.to_bits())
    }

    /// The value.
    pub fn value(self) -> f64 {
        f64::from_bits(self.0)
    }
}

impl From<f64> for ExactF64 {
    fn from(v: f64) -> Self {
        Self::new(v)
    }
}

pub(crate) fn exact(v: &[f64]) -> Vec<ExactF64> {
    v.iter().copied().map(ExactF64::new).collect()
}

pub(crate) fn values(v: &[ExactF64]) -> Vec<f64> {
    v.iter().map(|x| x.value()).collect()
}

/// Values of one variable set (Swift `SimVariableValues`); matrices as rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct VariableValues {
    /// Scalar variables.
    pub scalars: BTreeMap<String, ExactF64>,
    /// Vector variables.
    pub vectors: BTreeMap<String, Vec<ExactF64>>,
    /// Matrix variables, row by row.
    pub matrices: BTreeMap<String, Vec<Vec<ExactF64>>>,
}

/// Values of one parameter set (Swift `SimParameterValues`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct ParameterValues {
    /// String parameters.
    pub strings: BTreeMap<String, String>,
    /// Vector parameters.
    pub vectors: BTreeMap<String, Vec<ExactF64>>,
    /// Matrix parameters (rows, not checked to be rectangular, as Swift).
    pub matrices: BTreeMap<String, Vec<Vec<ExactF64>>>,
    /// Scalar map parameters.
    pub maps: BTreeMap<String, BTreeMap<String, ExactF64>>,
    /// Vector map parameters (`vectorMaps`).
    pub vector_maps: BTreeMap<String, BTreeMap<String, Vec<ExactF64>>>,
}

/// A registered break watcher (Swift `SimWatcherSnapshot`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct WatcherSnapshot {
    /// Watched scalar.
    pub variable: String,
    /// Threshold.
    pub threshold: ExactF64,
    /// `true`: fires above the threshold; `false`: below.
    pub is_greater: bool,
}

/// A store's position: the number of samples, not the samples (Swift `SimStoreSnapshot`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct StoreSnapshot {
    /// Samples held (restore truncates to this).
    pub history_length: usize,
    /// Store interval.
    pub store_interval: ExactF64,
    /// Next time a sample is due.
    pub next_store_time: ExactF64,
}

/// State of one system, leaf or composite (Swift `SimSystemSnapshot`). A composite's ports are its inputs and
/// outputs; its states, derivatives, parameters and watchers are empty and it has no next update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct SystemSnapshot {
    /// Inputs (composite: input ports).
    pub inputs: VariableValues,
    /// Outputs (composite: output ports).
    pub outputs: VariableValues,
    /// States.
    pub states: VariableValues,
    /// Derivatives (discrete systems: next states).
    pub ders: VariableValues,
    /// Parameters.
    pub parameters: ParameterValues,
    /// Store position.
    pub store: StoreSnapshot,
    /// Break watchers.
    pub watchers: Vec<WatcherSnapshot>,
    /// Next discrete update time of a leaf; `None` for composites (absent in JSON, as Swift's optional).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub next_update_time: Option<ExactF64>,
}

/// State of a whole simulation, keyed by system path (Swift `SimSimulationSnapshot`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "camelCase")
)]
pub struct SimSnapshot {
    /// Simulation time.
    pub current_time: ExactF64,
    /// Paths of the systems whose `pre_sim` ran, sorted.
    pub pre_sim_completed_paths: Vec<String>,
    /// Per-system state by path.
    pub systems: BTreeMap<String, SystemSnapshot>,
}
