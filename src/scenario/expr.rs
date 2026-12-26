// Copyright (c) 2026 the Sarita project authors

//! Expressions: a JSON tree over named variables, projection signals, the dispatched
//! event, the time and constants, with `+ − × ÷`, unary minus, `abs`, `min`, `max` and comparisons, and nothing
//! else.
//!
//! **Evaluation order** (the reproducibility rule): post-order, the left operand completely before the right,
//! every node exactly one IEEE-754 double operation rounded to nearest; no reassociation, no constant folding, no
//! fused multiply-add. A tree evaluates to the same bits wherever the same inputs reach it.

use super::num::Num;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Which variable set of a system a name refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VarSet {
    /// A state.
    State,
    /// An input.
    Input,
    /// An output.
    Output,
    /// A derivative.
    Der,
    /// A parameter (a vector, a matrix, or a scalar held as a vector of one value).
    Parameter,
}

/// A variable: system path (`/` between levels; omitted inside an expression system: its own), name, optional set
/// (default: the first of states, inputs, outputs that has the name) and optional element (row-major; required when
/// the variable or parameter holds more than one value).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VarName {
    /// The system's path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The variable's name.
    pub name: String,
    /// The set to look in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<VarSet>,
    /// The element of a vector or matrix, row-major (required when it holds more than one value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<usize>,
}

impl VarName {
    /// Variable `name` of the system at `system`.
    #[must_use]
    pub fn of(system: &str, name: &str) -> Self {
        Self {
            system: Some(system.to_string()),
            name: name.to_string(),
            set: None,
            element: None,
        }
    }
}

/// An expression. Binary forms are JSON arrays of two expressions (`{"add": [a, b]}`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expr {
    /// A constant.
    Const(Num),
    /// A model variable.
    Var(VarName),
    /// A projection signal (monitor atoms only).
    Signal(String),
    /// Element `i` of the dispatched event's bit-exact values.
    EventValue(usize),
    /// The dispatched event's description parsed as a number.
    EventNumber,
    /// The evaluation time in seconds.
    Time,
    /// `−e`.
    Neg(Box<Expr>),
    /// `|e|`.
    Abs(Box<Expr>),
    /// `a + b`.
    Add(Box<(Expr, Expr)>),
    /// `a − b`.
    Sub(Box<(Expr, Expr)>),
    /// `a × b`.
    Mul(Box<(Expr, Expr)>),
    /// `a ÷ b`.
    Div(Box<(Expr, Expr)>),
    /// `f64::min(a, b)`.
    Min(Box<(Expr, Expr)>),
    /// `f64::max(a, b)`.
    Max(Box<(Expr, Expr)>),
    /// `a < b` as 1 or 0.
    Lt(Box<(Expr, Expr)>),
    /// `a ≤ b` as 1 or 0.
    Le(Box<(Expr, Expr)>),
    /// `a > b` as 1 or 0.
    Gt(Box<(Expr, Expr)>),
    /// `a ≥ b` as 1 or 0.
    Ge(Box<(Expr, Expr)>),
    /// `a = b` as 1 or 0.
    Eq(Box<(Expr, Expr)>),
    /// `a ≠ b` as 1 or 0.
    Ne(Box<(Expr, Expr)>),
}

/// Why an expression could not be evaluated.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EvalError {
    /// An event term outside an event's actions.
    #[error("no event is being dispatched here")]
    NoEvent,
    /// `event_value` past the event's values.
    #[error("the event has {len} values, value {index} was asked for")]
    EventValueMissing {
        /// The index asked for.
        index: usize,
        /// How many values the event carries.
        len: usize,
    },
    /// `event_number` on a description that is not a number.
    #[error("the event description '{0}' is not a number")]
    NotANumber(String),
    /// A signal outside a monitor atom, or an unknown one.
    #[error("no signal '{0}' here")]
    UnknownSignal(String),
    /// A variable could not be read or written.
    #[error("variable {0}")]
    Variable(String),
}

/// What an expression reads. Every method has a default that refuses, so an environment provides only its terms.
pub trait Env {
    /// A model variable.
    fn var(&self, v: &VarName) -> Result<f64, EvalError> {
        Err(EvalError::Variable(format!(
            "'{}' is not available here",
            v.name
        )))
    }
    /// A projection signal.
    fn signal(&self, name: &str) -> Result<f64, EvalError> {
        Err(EvalError::UnknownSignal(name.to_string()))
    }
    /// The dispatched event's values.
    fn event_values(&self) -> Result<Vec<f64>, EvalError> {
        Err(EvalError::NoEvent)
    }
    /// The dispatched event's description.
    fn event_description(&self) -> Result<&str, EvalError> {
        Err(EvalError::NoEvent)
    }
    /// The evaluation time in seconds.
    fn time(&self) -> f64 {
        f64::NAN
    }
}

fn bool_value(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

impl Expr {
    /// The constant `x`.
    #[must_use]
    pub fn constant(x: f64) -> Self {
        Self::Const(Num(x))
    }

    /// Evaluates the tree in the documented order.
    ///
    /// # Errors
    /// [`EvalError`] for a term the environment cannot provide.
    pub fn eval(&self, env: &dyn Env) -> Result<f64, EvalError> {
        let pair = |p: &(Expr, Expr)| -> Result<(f64, f64), EvalError> {
            let a = p.0.eval(env)?;
            let b = p.1.eval(env)?;
            Ok((a, b))
        };
        Ok(match self {
            Self::Const(n) => n.0,
            Self::Var(v) => env.var(v)?,
            Self::Signal(name) => env.signal(name)?,
            Self::EventValue(index) => {
                let values = env.event_values()?;
                *values.get(*index).ok_or(EvalError::EventValueMissing {
                    index: *index,
                    len: values.len(),
                })?
            }
            Self::EventNumber => {
                let text = env.event_description()?;
                text.parse::<f64>()
                    .map_err(|_| EvalError::NotANumber(text.to_string()))?
            }
            Self::Time => env.time(),
            Self::Neg(e) => -e.eval(env)?,
            Self::Abs(e) => e.eval(env)?.abs(),
            Self::Add(p) => pair(p).map(|(a, b)| a + b)?,
            Self::Sub(p) => pair(p).map(|(a, b)| a - b)?,
            Self::Mul(p) => pair(p).map(|(a, b)| a * b)?,
            Self::Div(p) => pair(p).map(|(a, b)| a / b)?,
            Self::Min(p) => pair(p).map(|(a, b)| a.min(b))?,
            Self::Max(p) => pair(p).map(|(a, b)| a.max(b))?,
            Self::Lt(p) => pair(p).map(|(a, b)| bool_value(a < b))?,
            Self::Le(p) => pair(p).map(|(a, b)| bool_value(a <= b))?,
            Self::Gt(p) => pair(p).map(|(a, b)| bool_value(a > b))?,
            Self::Ge(p) => pair(p).map(|(a, b)| bool_value(a >= b))?,
            Self::Eq(p) => pair(p).map(|(a, b)| bool_value(a == b))?,
            Self::Ne(p) => pair(p).map(|(a, b)| bool_value(a != b))?,
        })
    }

    /// Calls `f` on every node in evaluation order with its path below `path` (`add[0]`, `neg`, …), stopping at
    /// the first error.
    pub fn walk<E>(
        &self,
        path: &str,
        f: &mut dyn FnMut(&Expr, &str) -> Result<(), E>,
    ) -> Result<(), E> {
        let child = |name: &str| format!("{path}.{name}");
        match self {
            Self::Neg(e) => e.walk(&child("neg"), f)?,
            Self::Abs(e) => e.walk(&child("abs"), f)?,
            Self::Add(p)
            | Self::Sub(p)
            | Self::Mul(p)
            | Self::Div(p)
            | Self::Min(p)
            | Self::Max(p) => {
                let name = self.operator();
                p.0.walk(&format!("{path}.{name}[0]"), f)?;
                p.1.walk(&format!("{path}.{name}[1]"), f)?;
            }
            Self::Lt(p) | Self::Le(p) | Self::Gt(p) | Self::Ge(p) | Self::Eq(p) | Self::Ne(p) => {
                let name = self.operator();
                p.0.walk(&format!("{path}.{name}[0]"), f)?;
                p.1.walk(&format!("{path}.{name}[1]"), f)?;
            }
            _ => {}
        }
        f(self, path)
    }

    /// The JSON key of the node.
    #[must_use]
    pub fn operator(&self) -> &'static str {
        match self {
            Self::Const(_) => "const",
            Self::Var(_) => "var",
            Self::Signal(_) => "signal",
            Self::EventValue(_) => "event_value",
            Self::EventNumber => "event_number",
            Self::Time => "time",
            Self::Neg(_) => "neg",
            Self::Abs(_) => "abs",
            Self::Add(_) => "add",
            Self::Sub(_) => "sub",
            Self::Mul(_) => "mul",
            Self::Div(_) => "div",
            Self::Min(_) => "min",
            Self::Max(_) => "max",
            Self::Lt(_) => "lt",
            Self::Le(_) => "le",
            Self::Gt(_) => "gt",
            Self::Ge(_) => "ge",
            Self::Eq(_) => "eq",
            Self::Ne(_) => "ne",
        }
    }
}
