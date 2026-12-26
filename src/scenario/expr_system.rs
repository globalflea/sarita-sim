// Copyright (c) 2026 the Sarita project authors

//! Expression systems: leaf systems whose equations are data. `do_step` evaluates
//! every rate in order into the derivatives, then every output in order, reading the system's own states, inputs,
//! outputs (and derivatives, with `"set": "der"`), its declared parameters (`"set": "parameter"`)
//! and the stage time.

use super::doc::{ExpressionSystemSpec, ParameterValue};
use super::error::ScenarioError;
use super::expr::{Env, EvalError, Expr, VarName, VarSet};
use super::vars::{par_read, values_in, write_in};
use sarita_sim_dynamics::{DynError, Dynamics, LeafData, LeafSystem, VarRef, VariableSet};

/// Module name reported by expression systems.
pub const EXPRESSION_MODULE: &str = "sarita.scenario";
/// Type name of an expression system that names none.
pub const EXPRESSION_TYPE: &str = "ExpressionSystem";

/// The behaviour of an expression system.
pub struct ExpressionDynamics {
    type_name: String,
    rates: Vec<(VarRef, Expr)>,
    outputs: Vec<(VarName, Expr)>,
}

struct LeafEnv<'a> {
    data: &'a LeafData,
    time: f64,
}

fn read_own(data: &LeafData, v: &VarName) -> Result<f64, EvalError> {
    let sets: Vec<&VariableSet> = match v.set {
        None => vec![&data.states, &data.inputs, &data.outputs],
        Some(VarSet::State) => vec![&data.states],
        Some(VarSet::Input) => vec![&data.inputs],
        Some(VarSet::Output) => vec![&data.outputs],
        Some(VarSet::Der) => vec![&data.ders],
        Some(VarSet::Parameter) => return par_read(&data.pars, v),
    };
    for set in sets {
        if let Some(values) = values_in(set, &v.name) {
            return match (v.element, values.len()) {
                (None, 1) => Ok(values[0]),
                (Some(i), n) if i < n => Ok(values[i]),
                (e, n) => Err(EvalError::Variable(format!(
                    "{} (length {n}) at element {e:?}",
                    v.name
                ))),
            };
        }
    }
    Err(EvalError::Variable(format!(
        "{} is not a variable of this system",
        v.name
    )))
}

impl Env for LeafEnv<'_> {
    fn var(&self, v: &VarName) -> Result<f64, EvalError> {
        read_own(self.data, v)
    }

    fn time(&self) -> f64 {
        self.time
    }
}

fn dyn_error(e: EvalError) -> DynError {
    DynError::InvalidConfiguration(format!("expression system: {e}"))
}

impl Dynamics for ExpressionDynamics {
    fn type_name(&self) -> &str {
        &self.type_name
    }

    fn module_name(&self) -> &str {
        EXPRESSION_MODULE
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        for (der, rate) in &self.rates {
            let value = rate.eval(&LeafEnv { data: d, time }).map_err(dyn_error)?;
            d.ders.set(*der, value)?;
        }
        for (name, value) in &self.outputs {
            let v = value.eval(&LeafEnv { data: d, time }).map_err(dyn_error)?;
            write_in(&mut d.outputs, name, v).map_err(dyn_error)?;
        }
        Ok(())
    }
}

/// Checks that every variable an expression of the system reads exists, before the first evaluation.
fn check_reads(d: &LeafData, expr: &Expr, path: &str) -> Result<(), ScenarioError> {
    expr.walk(path, &mut |node, at| match node {
        Expr::Var(v) => read_own(d, v)
            .map(|_| ())
            .map_err(|e| ScenarioError::invalid(at, "unknown_variable", e.to_string())),
        _ => Ok(()),
    })
}

/// Builds the leaf of `spec` (found at JSON path `path`): registers states, inputs and outputs in document order,
/// then checks every name its expressions read.
pub(crate) fn build_leaf(
    spec: &ExpressionSystemSpec,
    path: &str,
) -> Result<LeafSystem, ScenarioError> {
    let mut problem = None;
    let leaf = LeafSystem::new(|d: &mut LeafData| {
        for p in &spec.parameters {
            match &p.value {
                ParameterValue::Scalar(x) => d.pars.register_vector(&p.name, &[x.get()], ""),
                ParameterValue::Vector(xs) => {
                    let values: Vec<f64> = xs.iter().map(|x| x.get()).collect();
                    d.pars.register_vector(&p.name, &values, "");
                }
                ParameterValue::Matrix(rows) => {
                    let rows: Vec<Vec<f64>> = rows
                        .iter()
                        .map(|r| r.iter().map(|x| x.get()).collect())
                        .collect();
                    d.pars.register_matrix(&p.name, &rows, "");
                }
            }
        }
        let mut rates = Vec::new();
        for s in &spec.states {
            let (_, der) = d.state(&s.name, &s.der, s.initial.get(), "");
            rates.push((der, s.rate.clone()));
        }
        for i in &spec.inputs {
            d.input(&i.name, i.initial.get(), "");
        }
        let mut outputs = Vec::new();
        for o in &spec.outputs {
            d.output(&o.name, o.initial.get(), "");
            let name = VarName {
                system: None,
                name: o.name.clone(),
                set: Some(VarSet::Output),
                element: None,
            };
            outputs.push((name, o.value.clone()));
        }
        let checks = spec
            .states
            .iter()
            .enumerate()
            .map(|(k, s)| (&s.rate, format!("{path}.states[{k}].rate")));
        let checks = checks.chain(
            spec.outputs
                .iter()
                .enumerate()
                .map(|(k, o)| (&o.value, format!("{path}.outputs[{k}].value"))),
        );
        for (expr, at) in checks {
            if let Err(e) = check_reads(d, expr, &at) {
                problem.get_or_insert(e);
            }
        }
        ExpressionDynamics {
            type_name: spec
                .type_name
                .clone()
                .unwrap_or_else(|| EXPRESSION_TYPE.to_string()),
            rates,
            outputs,
        }
    });
    match problem {
        Some(e) => Err(e),
        None => Ok(leaf),
    }
}
