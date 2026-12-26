// Copyright (c) 2026 the Sarita project authors

//! Monitors built from [`MonitorDocument`]s: the projection ([`SignalProjection`]), the atoms and formulas, and
//! [`ScenarioMonitor`], a `HybridTraceMonitor` that can join late: attached to a run already under way.

use super::error::{ScenarioError, ScenarioRunError};
use super::expr::{Env, EvalError, Expr};
use super::monitor_doc::{AtomDoc, CompareOp, FormulaDoc, MonitorDocument};
use super::validate_monitor::check_monitor;
use super::vars::ModelEnv;
use crate::hybrid::HybridRunObserver;
use crate::hybrid::sarita_sim_dynamics::Simulation;
use crate::observation::SimObservation;
use crate::time::VirtualTime;
use crate::verification::{
    HybridProjection, HybridTraceMonitor, MonitorReport, SimProperty, TemporalFormula, TraceMonitor,
};
use std::sync::Arc;

/// The state a monitor checks: one value per signal.
pub type Signals = Vec<f64>;

/// The projection of a monitor: its signals, evaluated against the model (an evaluation error reads as NaN).
#[derive(Clone, Debug)]
pub struct SignalProjection {
    signals: Vec<(String, Expr)>,
}

impl SignalProjection {
    /// A projection of `signals` (name, expression), in order.
    pub(crate) fn new(signals: Vec<(String, Expr)>) -> Self {
        Self { signals }
    }

    /// The signal names, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.signals.iter().map(|(n, _)| n.as_str())
    }
}

impl HybridProjection for SignalProjection {
    type State = Signals;

    fn project(&self, simulation: &Simulation) -> Signals {
        let env = ModelEnv {
            simulation,
            event: None,
        };
        self.signals
            .iter()
            .map(|(_, e)| e.eval(&env).unwrap_or(f64::NAN))
            .collect()
    }
}

/// Atoms read the signals by name.
struct SignalEnv<'a> {
    names: &'a [String],
    values: &'a [f64],
}

impl Env for SignalEnv<'_> {
    fn signal(&self, name: &str) -> Result<f64, EvalError> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|i| self.values.get(i).copied())
            .ok_or_else(|| EvalError::UnknownSignal(name.to_string()))
    }
}

/// The signals of one monitor, found at `offset` in the projected state (several monitors share one state when a
/// scenario is explored).
#[derive(Clone)]
pub(crate) struct SignalNames {
    pub(crate) names: Arc<Vec<String>>,
    pub(crate) offset: usize,
}

fn value_of(names: &SignalNames, expr: &Expr) -> impl Fn(&Signals) -> f64 + Send + Sync + 'static {
    let SignalNames { names, offset } = names.clone();
    let expr = expr.clone();
    move |s: &Signals| {
        expr.eval(&SignalEnv {
            names: &names,
            values: s.get(offset..).unwrap_or_default(),
        })
        .unwrap_or(f64::NAN)
    }
}

pub(crate) fn property(atom: &AtomDoc, names: &SignalNames) -> SimProperty<Signals> {
    match atom {
        AtomDoc::AtMost { name, value, limit } => {
            SimProperty::at_most(name.as_str(), limit.get(), value_of(names, value))
        }
        AtomDoc::AtLeast { name, value, limit } => {
            SimProperty::at_least(name.as_str(), limit.get(), value_of(names, value))
        }
        AtomDoc::Within {
            name,
            value,
            lower,
            upper,
        } => SimProperty::within(
            name.as_str(),
            lower.get(),
            upper.get(),
            value_of(names, value),
        ),
        AtomDoc::Compare {
            name,
            left,
            op,
            right,
        } => {
            let (l, r) = (value_of(names, left), value_of(names, right));
            match op {
                CompareOp::Le => SimProperty::new(name.as_str(), move |s: &Signals| r(s) - l(s)),
                CompareOp::Ge => SimProperty::new(name.as_str(), move |s: &Signals| l(s) - r(s)),
            }
        }
    }
}

pub(crate) fn formula(
    doc: &FormulaDoc,
    names: &SignalNames,
) -> Result<TemporalFormula<Signals>, ScenarioRunError> {
    type F = TemporalFormula<Signals>;
    let f = |d: &FormulaDoc| formula(d, names);
    let window = |us: u64| VirtualTime::from_micros(us);
    Ok(match doc {
        FormulaDoc::Atom { atom } => F::atom(property(atom, names)),
        FormulaDoc::Not { f: g } => F::negated(f(g)?),
        FormulaDoc::And { l, r } => F::and(f(l)?, f(r)?),
        FormulaDoc::Or { l, r } => F::or(f(l)?, f(r)?),
        FormulaDoc::Implies { l, r } => F::implies(f(l)?, f(r)?),
        FormulaDoc::Next { f: g } => F::next(f(g)?),
        FormulaDoc::WeakNext { f: g } => F::weak_next(f(g)?),
        FormulaDoc::Always { f: g } => F::always(f(g)?),
        FormulaDoc::Eventually { f: g } => F::eventually(f(g)?),
        FormulaDoc::Until { l, r } => F::until(f(l)?, f(r)?),
        FormulaDoc::WeakUntil { l, r } => F::weak_until(f(l)?, f(r)?),
        FormulaDoc::AlwaysWithin { d_us, f: g } => F::always_within(window(*d_us)?, f(g)?),
        FormulaDoc::EventuallyWithin { d_us, f: g } => F::eventually_within(window(*d_us)?, f(g)?),
    })
}

/// A monitor of a scenario run (see the module documentation).
#[derive(Clone, Debug)]
pub struct ScenarioMonitor {
    document: MonitorDocument,
    inner: HybridTraceMonitor<SignalProjection>,
    fresh: HybridTraceMonitor<SignalProjection>,
}

impl ScenarioMonitor {
    /// Builds a monitor from a validated or unvalidated document (validated here; `path` prefixes error paths).
    ///
    /// # Errors
    /// [`ScenarioError::Invalid`] naming the JSON path at fault.
    pub fn new(document: MonitorDocument, path: &str) -> Result<Self, ScenarioError> {
        check_monitor(&document, path)?;
        let names = SignalNames {
            names: Arc::new(document.signals.iter().map(|s| s.name.clone()).collect()),
            offset: 0,
        };
        let invariants = document
            .invariants
            .iter()
            .map(|a| property(a, &names))
            .collect();
        let mut formulas = Vec::new();
        for (i, f) in document.formulas.iter().enumerate() {
            let built = formula(&f.formula, &names).map_err(|e| {
                ScenarioError::invalid(
                    format!("{path}.formulas[{i}]"),
                    "invalid_formula",
                    e.to_string(),
                )
            })?;
            formulas.push((f.name.clone(), built));
        }
        let monitor =
            TraceMonitor::new(invariants, Vec::new(), formulas, document.stop_on_violation)
                .map_err(|e| {
                    ScenarioError::invalid(
                        format!("{path}.formulas"),
                        "unbounded_formula",
                        e.to_string(),
                    )
                })?;
        let projection = SignalProjection {
            signals: document
                .signals
                .iter()
                .map(|s| (s.name.clone(), s.value.clone()))
                .collect(),
        };
        let inner = HybridTraceMonitor::new(monitor, projection, false);
        Ok(Self {
            document,
            fresh: inner.clone(),
            inner,
        })
    }

    /// The document it was built from.
    #[must_use]
    pub fn document(&self) -> &MonitorDocument {
        &self.document
    }

    /// The trace monitor.
    #[must_use]
    pub fn monitor(&self) -> &TraceMonitor<Signals> {
        self.inner.monitor()
    }

    /// One verdict per property now (invariants, then formulas).
    ///
    /// # Errors
    /// The evaluator's, for the undecided indices of a formula.
    pub fn reports(&self) -> Result<Vec<MonitorReport>, crate::verification::TraceError> {
        self.inner.monitor().finish()
    }

    pub(crate) fn observe(
        &mut self,
        o: &SimObservation,
        sim: &Simulation,
    ) -> Result<bool, ScenarioRunError> {
        HybridRunObserver::<ScenarioRunError>::observe(&mut self.inner, o, sim)
    }

    pub(crate) fn keyframe_captured(&mut self, time: VirtualTime) {
        HybridRunObserver::<ScenarioRunError>::keyframe_captured(&mut self.inner, time);
    }

    /// Rewinds to the keyframe at `time`, or restarts fresh if it kept nothing for it (it joined later).
    pub(crate) fn rewound(&mut self, time: VirtualTime) -> Result<(), ScenarioRunError> {
        if self.inner.kept_keyframes().any(|k| k == time) {
            HybridRunObserver::<ScenarioRunError>::rewound(&mut self.inner, time)
        } else {
            self.inner = self.fresh.clone();
            Ok(())
        }
    }
}
