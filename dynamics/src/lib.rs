// Copyright (c) 2026 the Sarita project authors

//! # sarita-sim-dynamics
//!
//! Continuous-time ODE and sampled-data block-diagram engine, the Rust port of Swift `Sarita Sim Dynamics`
//! (a workspace of its own): the integrators and solver configuration ([`ode`]); variable and parameter sets, the
//! leaf data and behaviour trait, errors and the oscillator and adder library systems ([`vars`], [`params`],
//! [`LeafData`], [`Dynamics`], [`library`]); composites with ports of every kind, port descriptors, parameter
//! forwarding and connections of every form ([`composite`], [`Model`]); the store and results ([`store`]); Swift's run
//! loop with discrete systems and the discrete library systems ([`Simulation::simulate`]); exact snapshots in Swift's
//! keyed layout, the system registry and, with feature
//! `serde`, the JSON configuration files ([`snapshot`], [`registry`], `config`); threshold watchers and the
//! rest of the library, `RigidBody` and `ReadTextInput` ([`Watchers`]); the hybrid horizon a DEVS bridge drives
//! ([`hybrid`]).

#![deny(unsafe_code)]

pub mod composite;
pub mod error;
pub mod hybrid;
pub mod leaf;
pub mod library;
pub mod math;
pub mod model;
pub mod ode;
pub mod params;
pub mod registry;
pub mod sim;
pub mod snapshot;
pub mod store;
pub mod system;
pub mod vars;

mod access;
#[cfg(feature = "serde")]
mod config;
mod engine;
mod port_links;
mod ports;
mod transfer;
mod watch;
mod wiring;

pub use composite::{COMPOSITE_MODULE, Composite, PortDescriptor, PortTarget, PortValue};
pub use error::DynError;
pub use hybrid::{Horizon, HorizonLimits, HorizonStatus, HybridGrid, HybridModel, HybridStepper, StateCrossing};
pub use leaf::LeafData;
pub use model::{Connection, Model, SetKind, SystemId};
pub use ode::{Observation, OdeError, OdeProblem, Solver, SolverKind, Tolerances, Verdict};
pub use params::{ParKind, ParMap, ParVectorMap, ParameterSet};
pub use registry::{MadeSystem, Registry};
pub use sim::Simulation;
pub use snapshot::{ExactF64, SimSnapshot, SystemSnapshot};
pub use system::{BareSystem, Dynamics, LeafSystem, Variant};
pub use vars::{Shape, VarKey, VarKind, VarRef, VariableSet};
pub use watch::Watchers;
