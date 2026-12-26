// Copyright (c) 2026 the Sarita project authors

//! Stateless schedule exploration: run a scenario again and again, each time changing a few of its decisions
//! (dropped packets, tie orders, model choices), to find a schedule that fails, shrink it, and replay it.
//!
//! - A scenario is anything that runs once under a [`crate::ChoiceOracle`] and says whether it failed
//!   ([`Scenario`]; closures qualify).
//! - [`ExploringOracle`] makes, steers and records every decision of a run, following the alignment rule:
//!   steering a decision never shifts a later draw.
//! - [`DevsScenario`] is a ready-made scenario for a model on the event list, checked by a monitor for
//!   [`ExplorationProperties`] (tie orders optionally explored); [`ExplorationProperties::judge`] checks a run a
//!   hand-written scenario made. `HybridScenario` (feature `hybrid`) does the same over the hybrid bridge, in
//!   slices so the stop check reaches into a long run.
//! - [`ScheduleExplorer`] runs the schedules of an [`ExplorationStrategy`] and returns an [`ExplorationReport`];
//!   it also minimises and replays [`Counterexample`]s.
//!
//! Everything is a function of the scenario, the seed and the settings: schedules are numbered in the order they
//! run, maps are ordered, and the kernel never reads the clock (a time limit is the caller's stop check).

mod counterexample;
mod explore;
#[cfg(feature = "hybrid")]
mod hybrid;
mod kernel;
mod minimise;
mod mode;
mod options;
mod oracle;
mod properties;
mod report;
mod run;
mod scenario;
mod search;

pub use counterexample::{Counterexample, Deviation, ExploredChoice};
pub use explore::{Minimised, Replayed};
#[cfg(feature = "hybrid")]
pub use hybrid::{
    DEFAULT_SLICE_STEPS, HybridExplorationModel, HybridScenario, HybridScenarioError,
};
pub use kernel::{DevsExplorationModel, DevsModel, DevsScenario, KernelScenarioError};
pub use mode::KeyedOutcomes;
pub use options::{ExplorationStrategy, ScheduleExplorer};
pub use oracle::ExploringOracle;
pub use properties::{ExplorationProperties, MonitoredRun, ScenarioViolation};
pub use report::{ExplorationReport, ExplorerError, StopReason};
pub use scenario::{Failure, Progress, Scenario, ScenarioRun};
