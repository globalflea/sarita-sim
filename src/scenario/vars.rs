// Copyright (c) 2026 the Sarita project authors

//! Reading and writing named variables of the model (the `var` term and the `set` action), and the environments
//! expressions are evaluated in against the model.

use super::expr::{Env, EvalError, VarName, VarSet};
use crate::event::SimEvent;
use sarita_sim_dynamics::{
    Model, ParKind, ParameterSet, SetKind, Simulation, SystemId, VarKind, VariableSet,
};

/// The sets searched for a name without an explicit set, in order.
pub(crate) const SEARCH_ORDER: [SetKind; 3] = [SetKind::States, SetKind::Inputs, SetKind::Outputs];

fn var_error(v: &VarName, what: impl std::fmt::Display) -> EvalError {
    let system = v.system.as_deref().unwrap_or("<own>");
    EvalError::Variable(format!("{system}.{}: {what}", v.name))
}

fn set_kind(set: VarSet) -> Option<SetKind> {
    match set {
        VarSet::State => Some(SetKind::States),
        VarSet::Input => Some(SetKind::Inputs),
        VarSet::Output => Some(SetKind::Outputs),
        VarSet::Der => Some(SetKind::Ders),
        VarSet::Parameter => None,
    }
}

/// The value at `element` of `values` (no element: the variable must hold exactly one value).
fn pick(values: &[f64], v: &VarName) -> Result<f64, EvalError> {
    match v.element {
        None if values.len() == 1 => Ok(values[0]),
        None => Err(var_error(
            v,
            format!("holds {} values: give an element", values.len()),
        )),
        Some(i) => values
            .get(i)
            .copied()
            .ok_or_else(|| var_error(v, format!("has no element {i} (length {})", values.len()))),
    }
}

/// The values of `name` in `set`, `None` if it is not there.
pub(crate) fn values_in<'a>(set: &'a VariableSet, name: &str) -> Option<&'a [f64]> {
    set.slot(name).map(|r| set.values(r))
}

/// Writes `value` at `v.element` of `name` in `set` (scalar, vector or matrix element).
pub(crate) fn write_in(set: &mut VariableSet, v: &VarName, value: f64) -> Result<(), EvalError> {
    let kind = set
        .kind(&v.name)
        .ok_or_else(|| var_error(v, "is not in the set"))?;
    let current = values_in(set, &v.name).unwrap_or_default().to_vec();
    let index = match (v.element, current.len()) {
        (None, 1) => 0,
        (None, n) => return Err(var_error(v, format!("holds {n} values: give an element"))),
        (Some(i), n) if i < n => i,
        (Some(i), n) => return Err(var_error(v, format!("has no element {i} (length {n})"))),
    };
    let result = match kind {
        VarKind::Scalar => set.set_scalar(v.name.as_str(), value),
        VarKind::Vector | VarKind::Matrix => {
            let mut values = current;
            values[index] = value;
            if kind == VarKind::Vector {
                set.set_vector(v.name.as_str(), &values)
            } else {
                set.set_matrix(v.name.as_str(), &values)
            }
        }
    };
    result.map_err(|e| var_error(v, e))
}

/// The values of a number parameter, flattened row-major (a matrix's rows may differ in length, as in Swift's
/// `[[Double]]`): a vector or a matrix. A scalar parameter is a vector of one value.
fn par_values(pars: &ParameterSet, v: &VarName) -> Result<Vec<f64>, EvalError> {
    match pars.kind(&v.name) {
        Some(ParKind::Vector) => pars.get_vector(&v.name).map(<[f64]>::to_vec),
        Some(ParKind::Matrix) => pars.get_matrix(&v.name).map(|rows| rows.concat()),
        Some(_) => return Err(var_error(v, "is not a number parameter (vector or matrix)")),
        None => return Err(var_error(v, "no such parameter")),
    }
    .map_err(|e| var_error(v, e))
}

/// Reads parameter `v.name` of `pars`: its only value without an element, else the element (row-major).
pub(crate) fn par_read(pars: &ParameterSet, v: &VarName) -> Result<f64, EvalError> {
    pick(&par_values(pars, v)?, v)
}

/// Writes one value of parameter `v.name` of `pars` (its only value without an element, else the element).
pub(crate) fn par_write(pars: &mut ParameterSet, v: &VarName, value: f64) -> Result<(), EvalError> {
    let mut values = par_values(pars, v)?;
    let index = match (v.element, values.len()) {
        (None, 1) => 0,
        (None, n) => return Err(var_error(v, format!("holds {n} values: give an element"))),
        (Some(i), n) if i < n => i,
        (Some(i), n) => return Err(var_error(v, format!("has no element {i} (length {n})"))),
    };
    values[index] = value;
    let written = if pars.kind(&v.name) == Some(ParKind::Matrix) {
        let mut rows = pars
            .get_matrix(&v.name)
            .map_err(|e| var_error(v, e))?
            .to_vec();
        let mut flat = values.into_iter();
        for cell in rows.iter_mut().flat_map(|row| row.iter_mut()) {
            *cell = flat.next().unwrap_or(*cell);
        }
        pars.set_matrix(&v.name, &rows)
    } else {
        pars.set_vector(&v.name, &values)
    };
    written.map_err(|e| var_error(v, e))
}

/// The system a variable names (its own system `own` when it names none).
pub(crate) fn system_of(
    model: &Model,
    v: &VarName,
    own: Option<SystemId>,
) -> Result<SystemId, EvalError> {
    match (&v.system, own) {
        (Some(path), _) => model.find(path).map_err(|e| var_error(v, e)),
        (None, Some(id)) => Ok(id),
        (None, None) => Err(var_error(v, "names no system")),
    }
}

/// Reads `v` from the model.
pub(crate) fn read_var(
    model: &Model,
    v: &VarName,
    own: Option<SystemId>,
) -> Result<f64, EvalError> {
    let id = system_of(model, v, own)?;
    if v.set == Some(VarSet::Parameter) {
        let pars = model.pars(id, &v.name).map_err(|e| var_error(v, e))?;
        return par_read(pars, v);
    }
    let explicit;
    let kinds: &[SetKind] = match v.set.and_then(set_kind) {
        Some(kind) => {
            explicit = [kind];
            &explicit
        }
        None => &SEARCH_ORDER,
    };
    for kind in kinds {
        if let Ok(set) = model.set(id, *kind)
            && let Some(values) = values_in(set, &v.name)
        {
            return pick(values, v);
        }
    }
    Err(var_error(v, "no such variable"))
}

/// Writes `value` to `v` in the model.
pub(crate) fn write_var(model: &mut Model, v: &VarName, value: f64) -> Result<(), EvalError> {
    let id = system_of(model, v, None)?;
    if v.set == Some(VarSet::Parameter) {
        let pars = model.pars_mut(id, &v.name).map_err(|e| var_error(v, e))?;
        return par_write(pars, v, value);
    }
    let kind = match v.set.and_then(set_kind) {
        Some(kind) => kind,
        None => SEARCH_ORDER
            .into_iter()
            .find(|k| model.set(id, *k).is_ok_and(|s| s.contains(&v.name)))
            .ok_or_else(|| var_error(v, "no such variable"))?,
    };
    let set = model.set_mut(id, kind).map_err(|e| var_error(v, e))?;
    write_in(set, v, value)
}

/// Handlers and projections: the model, and the dispatched event if there is one.
pub(crate) struct ModelEnv<'a> {
    pub(crate) simulation: &'a Simulation,
    pub(crate) event: Option<&'a SimEvent>,
}

impl Env for ModelEnv<'_> {
    fn var(&self, v: &VarName) -> Result<f64, EvalError> {
        read_var(self.simulation.model(), v, None)
    }

    fn event_values(&self) -> Result<Vec<f64>, EvalError> {
        let event = self.event.ok_or(EvalError::NoEvent)?;
        Ok(event.hybrid_values().unwrap_or_default())
    }

    fn event_description(&self) -> Result<&str, EvalError> {
        self.event
            .map(|e| e.description.as_str())
            .ok_or(EvalError::NoEvent)
    }

    fn time(&self) -> f64 {
        self.simulation.time()
    }
}
