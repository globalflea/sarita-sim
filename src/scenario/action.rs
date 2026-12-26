// Copyright (c) 2026 the Sarita project authors

//! Actions: what a handler does, as data. An action list runs in order; each action
//! sees the effects of the ones before it.

use super::expr::{Expr, VarName};
use serde::{Deserialize, Serialize};

fn is_zero(p: &i32) -> bool {
    *p == 0
}

/// One action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Write a variable.
    Set(SetAction),
    /// Schedule an event after a delay.
    Schedule(ScheduleAction),
    /// Cancel the pending events of a tag.
    Cancel(CancelAction),
    /// A yes/no decision through the oracle.
    Bernoulli(BernoulliAction),
    /// A choice among branches through the oracle.
    Uniform(UniformAction),
    /// End the run after this handler (`HybridContext::stop`).
    Stop,
    /// Call a native action of the run's [`super::ScenarioRegistry`].
    Native(NativeCall),
}

/// `{"native": {"name": N, "args": [EXPR], "text": S}}`: native action `N` with the values of `args` and `text`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeCall {
    /// The registered name.
    pub name: String,
    /// Arguments, evaluated in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<Expr>,
    /// A text argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `{"set": {"target": VAR, "value": EXPR}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAction {
    /// The variable written (must name its system).
    pub target: VarName,
    /// The value.
    pub value: Expr,
}

/// `{"schedule": {...}}`: `delay_us` (whole µs) or `delay_s` (an expression in seconds, rounded to µs) or neither
/// (zero delay); `description` or `values` or neither.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleAction {
    /// The event's tag.
    pub tag: String,
    /// A constant delay in µs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_us: Option<u64>,
    /// A delay in seconds, computed (`VirtualTime::from_secs_f64`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_s: Option<Expr>,
    /// The event's priority (default 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub priority: i32,
    /// The event's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Values carried bit-exactly in the description (`SimEvent::with_values`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Expr>>,
}

/// `{"cancel": {"tag": T}}`: every pending event with tag `T`, and those this action list scheduled before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelAction {
    /// The tag.
    pub tag: String,
}

/// `{"bernoulli": {"site": S, "p": EXPR, "then": [...], "else": [...]}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BernoulliAction {
    /// The choice point's site (`ChoicePoint::custom`).
    pub site: String,
    /// The probability of `then`.
    pub p: Expr,
    /// Actions when the outcome is yes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub then: Vec<Action>,
    /// Actions when the outcome is no.
    #[serde(default, rename = "else", skip_serializing_if = "Vec::is_empty")]
    pub otherwise: Vec<Action>,
}

/// `{"uniform": {"site": S, "branches": [[...], ...]}}`: one `f64` drawn always, natural outcome
/// `floor(draw × n)`, then the oracle's `choose` among the `n` branches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UniformAction {
    /// The choice point's site (`ChoicePoint::custom_with_arity`).
    pub site: String,
    /// The branches (at least one).
    pub branches: Vec<Vec<Action>>,
}
