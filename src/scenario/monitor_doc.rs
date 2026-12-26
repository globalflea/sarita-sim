// Copyright (c) 2026 the Sarita project authors

//! Monitors as data: a projection (named signals), invariants and bounded formulas.
//! Formulas use the JSON of the Swift verdict fixtures (`tests/fixtures/swift/verdicts.json`): `op` with `f`, `l`,
//! `r`, `d_us`; atoms keep the fixtures' `kind`, `name`, `limit`, `lower`, `upper` and add `value`, an expression
//! over the signals.

use super::expr::Expr;
use super::num::Num;
use serde::{Deserialize, Serialize};

/// A monitor: what to read from the model, and what must hold of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorDocument {
    /// Schema of the document ([`super::SCENARIO_SCHEMA`]).
    pub schema: u32,
    /// The monitor's name.
    pub name: String,
    /// The projection: the state the properties see, one value per signal.
    pub signals: Vec<SignalSpec>,
    /// State properties, each checked at every observation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<AtomDoc>,
    /// Bounded formulas, each read as `Always`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formulas: Vec<NamedFormula>,
    /// Stop the run at the first violation.
    #[serde(default)]
    pub stop_on_violation: bool,
}

/// A named signal: an expression over model variables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSpec {
    /// The signal's name.
    pub name: String,
    /// Its value.
    pub value: Expr,
}

/// A formula with its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedFormula {
    /// The name reported with its verdict.
    pub name: String,
    /// The formula.
    pub formula: FormulaDoc,
}

/// A temporal formula (`TemporalFormula`) in the fixtures' JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum FormulaDoc {
    /// A state property.
    Atom {
        /// The property.
        atom: AtomDoc,
    },
    /// `¬f`.
    Not {
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// `l ∧ r`.
    And {
        /// Left.
        l: Box<FormulaDoc>,
        /// Right.
        r: Box<FormulaDoc>,
    },
    /// `l ∨ r`.
    Or {
        /// Left.
        l: Box<FormulaDoc>,
        /// Right.
        r: Box<FormulaDoc>,
    },
    /// `l → r`.
    Implies {
        /// Left.
        l: Box<FormulaDoc>,
        /// Right.
        r: Box<FormulaDoc>,
    },
    /// Strong next.
    Next {
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// Weak next.
    WeakNext {
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// `□f` (unbounded: refused by the online monitor).
    Always {
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// `◇f` (unbounded: refused by the online monitor).
    Eventually {
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// `l U r` (unbounded).
    Until {
        /// Left.
        l: Box<FormulaDoc>,
        /// Right.
        r: Box<FormulaDoc>,
    },
    /// `l W r` (unbounded).
    WeakUntil {
        /// Left.
        l: Box<FormulaDoc>,
        /// Right.
        r: Box<FormulaDoc>,
    },
    /// `□[≤d] f`.
    AlwaysWithin {
        /// The window in µs.
        d_us: u64,
        /// The operand.
        f: Box<FormulaDoc>,
    },
    /// `◇[≤d] f`.
    EventuallyWithin {
        /// The window in µs.
        d_us: u64,
        /// The operand.
        f: Box<FormulaDoc>,
    },
}

/// The comparison of a `compare` atom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    /// `left ≤ right`, margin `right − left`.
    Le,
    /// `left ≥ right`, margin `left − right`.
    Ge,
}

/// A state property with a robustness margin, over the signals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AtomDoc {
    /// `value ≤ limit`, margin `limit − value`.
    AtMost {
        /// The property's name.
        name: String,
        /// The value checked.
        value: Expr,
        /// The limit.
        limit: Num,
    },
    /// `value ≥ limit`, margin `value − limit`.
    AtLeast {
        /// The property's name.
        name: String,
        /// The value checked.
        value: Expr,
        /// The limit.
        limit: Num,
    },
    /// `lower ≤ value ≤ upper`, margin `min(value − lower, upper − value)`.
    Within {
        /// The property's name.
        name: String,
        /// The value checked.
        value: Expr,
        /// The lower edge.
        lower: Num,
        /// The upper edge.
        upper: Num,
    },
    /// `left op right`.
    Compare {
        /// The property's name.
        name: String,
        /// The left side.
        left: Expr,
        /// The comparison.
        op: CompareOp,
        /// The right side.
        right: Expr,
    },
}

impl AtomDoc {
    /// The property's name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::AtMost { name, .. }
            | Self::AtLeast { name, .. }
            | Self::Within { name, .. }
            | Self::Compare { name, .. } => name,
        }
    }

    /// The expressions of the atom with their JSON keys.
    #[must_use]
    pub fn expressions(&self) -> Vec<(&'static str, &Expr)> {
        match self {
            Self::AtMost { value, .. }
            | Self::AtLeast { value, .. }
            | Self::Within { value, .. } => {
                vec![("value", value)]
            }
            Self::Compare { left, right, .. } => vec![("left", left), ("right", right)],
        }
    }
}
