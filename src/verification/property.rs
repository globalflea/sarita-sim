// Copyright (c) 2026 the Sarita project authors

//! State properties with a robustness margin.

use std::fmt;
use std::sync::Arc;

/// A state property as one real-valued function: it holds exactly when `margin(state) >= 0`, and the margin says
/// by how much, so the yes/no verdict and the robustness come from the same code.
///
/// Margins are taken at the recorded samples only: a peak between two samples can be missed. A margin that is not
/// a number is a violation with its own witness, never a silent "false".
pub struct SimProperty<S> {
    name: String,
    unit: Option<String>,
    margin: Arc<dyn Fn(&S) -> f64 + Send + Sync>,
}

impl<S> SimProperty<S> {
    /// A property named `name` that holds when `margin` is at least 0.
    pub fn new(
        name: impl Into<String>,
        margin: impl Fn(&S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            unit: None,
            margin: Arc::new(margin),
        }
    }

    /// The same property with a unit for its margin, e.g. `"m"`.
    #[must_use]
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// A yes/no property: margin `+∞` when it holds and `−∞` when not, so inside "and"/"or" it never hides a
    /// measured margin.
    pub fn boolean(
        name: impl Into<String>,
        holds: impl Fn(&S) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, move |state| {
            if holds(state) {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            }
        })
    }

    /// `value(state) <= limit`, with margin `limit − value`.
    pub fn at_most(
        name: impl Into<String>,
        limit: f64,
        value: impl Fn(&S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, move |state| limit - value(state))
    }

    /// `value(state) >= limit`, with margin `value − limit`.
    pub fn at_least(
        name: impl Into<String>,
        limit: f64,
        value: impl Fn(&S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, move |state| value(state) - limit)
    }

    /// `low <= value(state) <= high`, with margin the distance to the nearer edge (negative outside).
    pub fn within(
        name: impl Into<String>,
        low: f64,
        high: f64,
        value: impl Fn(&S) -> f64 + Send + Sync + 'static,
    ) -> Self {
        Self::new(name, move |state| {
            let v = value(state);
            (v - low).min(high - v)
        })
    }

    /// The property's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The unit of the margin, if it has one.
    #[must_use]
    pub fn unit(&self) -> Option<&str> {
        self.unit.as_deref()
    }

    /// The margin at `state`: at least 0 when the property holds.
    pub fn margin(&self, state: &S) -> f64 {
        (self.margin)(state)
    }
}

impl<S> Clone for SimProperty<S> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            unit: self.unit.clone(),
            margin: Arc::clone(&self.margin),
        }
    }
}

impl<S> fmt::Debug for SimProperty<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimProperty")
            .field("name", &self.name)
            .field("unit", &self.unit)
            .finish_non_exhaustive()
    }
}

impl<S> fmt::Display for SimProperty<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
