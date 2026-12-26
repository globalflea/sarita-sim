// Copyright (c) 2026 the Sarita project authors

//! Scenarios as data (feature `scenario`): what a
//! user writes as Rust code for the hybrid bridge (handlers, projections, property atoms, scenario builders) as
//! JSON documents that Rust interprets, because the C interface never calls back into its caller.
//!
//! - [`ScenarioDocument`]: the dynamics configuration, [expression systems](ExpressionSystemSpec), connections,
//!   the run, initial events, and handlers as [`Action`] lists keyed by event tag, state-event rule and discrete
//!   step.
//! - [`Expr`]: the expression tree (constants, variables, signals, event values, time, `+ − × ÷`, unary minus,
//!   `abs`, `min`, `max`, comparisons) with a fixed evaluation order.
//! - [`MonitorDocument`]: a projection of named signals, invariants and bounded formulas in the JSON of the Swift
//!   verdict fixtures.
//! - [`ScenarioHandler`] (a `HybridHandler`), [`SignalProjection`] (a `HybridProjection`), [`ScenarioMonitor`]:
//!   the interpreter.
//! - [`ScenarioRun`]: a document running on the bridge in bounded calls (step, scrub, keyframes, monitors,
//!   series, observations); the Rust half of the C handle. [`ScenarioRun::step_until`] stops on the sample grid at
//!   or before a time; [`ScenarioRun::replaying`] replays a choice log.
//! - [`explore`]: the explorer over a document ([`ExploreOptions`] in, [`ExploreReport`] out), properties from its
//!   monitors, cancellable between the slices of a run.
//! - [`ScenarioRegistry`]: native system types and native actions (`fn` pointers) registered from Rust, the escape
//!   hatch for what data cannot express; [`RANDOM_DELAY`] is the built-in example.
//!
//! Every document has `"schema": 1`; unknown fields are errors; every error names its JSON path.

mod action;
mod build;
mod doc;
mod error;
mod explore;
mod explore_report;
mod expr;
mod expr_system;
mod handler;
mod monitor;
mod monitor_doc;
mod native;
mod num;
mod observer;
mod oracle;
mod report;
mod run;
mod run_step;
mod validate;
mod validate_monitor;
mod vars;

pub use action::{
    Action, BernoulliAction, CancelAction, NativeCall, ScheduleAction, SetAction, UniformAction,
};
pub use doc::{
    ConnectionSpec, EventSpec, ExpressionSystemSpec, InitialValue, InputSpec, OutputSpec,
    ParameterSpec, ParameterValue, RunSpec, ScenarioDocument, SolverSpec, StateRule, StateSpec,
    WatchSpec,
};
pub use error::{ScenarioError, ScenarioRunError, run_kind};
pub use explore::{
    DocumentScenario, ExploreBuild, ExploreHandler, ExploreModel, ExploreOptions, ExploreRunError,
    StrategyDoc, document_scenario, explore,
};
pub use explore_report::{
    CounterexampleJson, ExploreReport, SiteJson, StopJson, choice_log_from_json,
};
pub use expr::{Env, EvalError, Expr, VarName, VarSet};
pub use expr_system::{EXPRESSION_MODULE, EXPRESSION_TYPE, ExpressionDynamics};
pub use handler::ScenarioHandler;
pub use monitor::{ScenarioMonitor, SignalProjection, Signals};
pub use monitor_doc::{AtomDoc, CompareOp, FormulaDoc, MonitorDocument, NamedFormula, SignalSpec};
pub use native::{NativeAction, NativeArgs, RANDOM_DELAY, ScenarioRegistry};
pub use num::Num;
pub use observer::{DEFAULT_LOG_CAPACITY, ObservationBatch, ObservationRecord, ObservedPoint};
pub use report::{
    MonitorStatusJson, MonitorStatusReport, RunSummaryJson, ScenarioSummary, SystemJson,
    VerdictJson,
};
pub use run::{RunOutcome, ScenarioRun};

use serde::de::DeserializeOwned;

/// The schema number of every scenario document this crate reads and writes.
pub const SCENARIO_SCHEMA: u32 = 1;

/// Parses `text` as `T`, naming the JSON path of the first error.
fn parse<T: DeserializeOwned>(text: &str) -> Result<T, ScenarioError> {
    let mut de = serde_json::Deserializer::from_str(text);
    let parsed: Result<T, _> = serde_path_to_error::deserialize(&mut de);
    let value = parsed.map_err(|e| {
        let path = e.path().to_string();
        let inner = e.into_inner();
        ScenarioError::Parse {
            path: if path == "." { String::new() } else { path },
            line: inner.line(),
            column: inner.column(),
            message: inner.to_string(),
        }
    })?;
    de.end().map_err(|e| ScenarioError::Parse {
        path: String::new(),
        line: e.line(),
        column: e.column(),
        message: e.to_string(),
    })?;
    Ok(value)
}

impl ScenarioDocument {
    /// Parses a scenario document and validates what needs no model (names are checked when it is built).
    ///
    /// # Errors
    /// [`ScenarioError::Parse`] or [`ScenarioError::Invalid`], naming the JSON path.
    pub fn from_json(text: &str) -> Result<Self, ScenarioError> {
        let doc: Self = parse(text)?;
        validate::check_document(&doc)?;
        Ok(doc)
    }

    /// The document as JSON text (compact; numbers exact: `from_json(to_json(d)) == d`).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

impl MonitorDocument {
    /// Parses and validates a monitor document.
    ///
    /// # Errors
    /// [`ScenarioError::Parse`] or [`ScenarioError::Invalid`], naming the JSON path.
    pub fn from_json(text: &str) -> Result<Self, ScenarioError> {
        let doc: Self = parse(text)?;
        validate_monitor::check_monitor(&doc, "")?;
        Ok(doc)
    }

    /// The document as JSON text.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}
