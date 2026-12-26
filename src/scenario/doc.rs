// Copyright (c) 2026 the Sarita project authors

//! The scenario document as plain serde types.

use super::action::Action;
use super::expr::{Expr, VarName};
use super::monitor_doc::MonitorDocument;
use super::num::Num;
use sarita_sim_dynamics::{Solver, SolverKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn is_zero(p: &i32) -> bool {
    *p == 0
}

fn empty_model() -> serde_json::Value {
    serde_json::json!({ "systems": {} })
}

/// A scenario: the model, the run, the initial events, the handlers as data, and the monitors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioDocument {
    /// Schema of the document ([`super::SCENARIO_SCHEMA`]).
    pub schema: u32,
    /// The dynamics configuration, as `Simulation::load_config_json` reads it.
    #[serde(default = "empty_model")]
    pub model: serde_json::Value,
    /// Leaf systems defined by expressions, built after `model`, as roots, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expression_systems: Vec<ExpressionSystemSpec>,
    /// Connections made once every system exists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ConnectionSpec>,
    /// Values written once the model is built, in order (states, inputs, outputs, parameter elements).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub initial: Vec<InitialValue>,
    /// How to run.
    pub run: RunSpec,
    /// Events pending at the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventSpec>,
    /// Actions by event tag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on_event: BTreeMap<String, Vec<Action>>,
    /// Watchers and the actions of their state events.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_state_event: Vec<StateRule>,
    /// Actions after the discrete systems due at a boundary ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_discrete_step: Vec<Action>,
    /// Monitors attached from the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monitors: Vec<MonitorDocument>,
}

/// The run: times in whole µs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSpec {
    /// The run's end.
    pub until_us: u64,
    /// The sample grid's interval (at least 1).
    pub sample_interval_us: u64,
    /// A keyframe every this long (at least 1), on a grid anchored at the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframe_interval_us: Option<u64>,
    /// Seed of the run's generator (the oracle).
    #[serde(default)]
    pub seed: u64,
    /// The solver (default RK4).
    #[serde(default)]
    pub solver: SolverSpec,
    /// Handler steps allowed at one µs (default 10 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_instant_limit: Option<usize>,
    /// The clock's cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_duration_us: Option<u64>,
}

/// The solver: `kind`'s Swift defaults (`rk4`: tolerances 0; `ck54`: 1e-10 / 1e-4; `dp5`: the same with dense
/// output), each field overridable.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverSpec {
    /// The algorithm.
    pub kind: SolverKind,
    /// Absolute error tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute_error: Option<Num>,
    /// Relative error tolerance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_error: Option<Num>,
    /// `dp5` dense output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dense_output: Option<bool>,
}

impl Default for SolverSpec {
    fn default() -> Self {
        Self {
            kind: SolverKind::Rk4,
            absolute_error: None,
            relative_error: None,
            dense_output: None,
        }
    }
}

impl SolverSpec {
    /// The solver it describes.
    #[must_use]
    pub fn solver(&self) -> Solver {
        let base = match self.kind {
            SolverKind::Rk4 => Solver::rk4(),
            SolverKind::Ck54 => Solver::cash_karp(),
            SolverKind::Dp5 => Solver::dormand_prince5(),
        };
        let tolerances = base.with_tolerances(
            self.absolute_error.map_or(base.absolute_error, Num::get),
            self.relative_error.map_or(base.relative_error, Num::get),
        );
        tolerances.with_dense_output(self.dense_output.unwrap_or(base.dense_output))
    }
}

/// An initial event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventSpec {
    /// When (whole µs).
    pub at_us: u64,
    /// The tag.
    pub tag: String,
    /// The priority (default 0; lower first at one time).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub priority: i32,
    /// The description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Values carried bit-exactly (`SimEvent::with_values`); not with `description`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Num>>,
}

/// `{"target": VAR, "value": NUM}`: a value written when the run is built, before the first step.
/// The target names its system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InitialValue {
    /// The variable written.
    pub target: VarName,
    /// The value.
    pub value: Num,
}

/// A connection between two systems' variables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionSpec {
    /// The source system's path.
    pub from: String,
    /// The source variable (output, state or derivative).
    pub output: String,
    /// The target system's path.
    pub to: String,
    /// The target input.
    pub input: String,
    /// An element of a vector output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<i64>,
}

/// A leaf system defined by expressions over its own variables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpressionSystemSpec {
    /// The root name.
    pub name: String,
    /// The reported type name (default `ExpressionSystem`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// States, in packing order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<StateSpec>,
    /// Inputs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<InputSpec>,
    /// Outputs, evaluated after the rates, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<OutputSpec>,
    /// Variables recorded at every sample, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stores: Vec<String>,
    /// Parameters, registered in order before the variables (read with `"set": "parameter"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ParameterSpec>,
}

/// A parameter of an expression system: a number (a scalar parameter, held as a vector of one value), an array of
/// numbers (a vector) or an array of rows (a matrix).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterSpec {
    /// The parameter's name.
    pub name: String,
    /// Its initial value.
    pub value: ParameterValue,
}

/// The value of a [`ParameterSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParameterValue {
    /// One number.
    Scalar(Num),
    /// Numbers.
    Vector(Vec<Num>),
    /// Rows of numbers.
    Matrix(Vec<Vec<Num>>),
}

/// A state, its derivative's name, its initial value and its rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSpec {
    /// The state's name.
    pub name: String,
    /// The derivative's name.
    pub der: String,
    /// The initial value.
    pub initial: Num,
    /// The derivative.
    pub rate: Expr,
}

/// An input and its initial value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    /// The input's name.
    pub name: String,
    /// The initial value.
    pub initial: Num,
}

/// An output, its initial value and its value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSpec {
    /// The output's name.
    pub name: String,
    /// The initial value.
    pub initial: Num,
    /// The value set at every evaluation.
    pub value: Expr,
}

/// A watcher and the actions of its state events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateRule {
    /// The watcher.
    pub watch: WatchSpec,
    /// What its state event does.
    #[serde(default)]
    pub actions: Vec<Action>,
}

/// A variable crossing a level: exactly one of `below` (`add_break_smaller`) and `above` (`add_break_greater`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchSpec {
    /// The system's path.
    pub system: String,
    /// The variable.
    pub variable: String,
    /// Fires when the variable falls below this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<Num>,
    /// Fires when the variable rises above this level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<Num>,
}

impl WatchSpec {
    /// The description of its state events: `"<system path>.<variable>"`.
    #[must_use]
    pub fn source(&self) -> String {
        format!("{}.{}", self.system, self.variable)
    }
}
