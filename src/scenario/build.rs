// Copyright (c) 2026 the Sarita project authors

//! Building a run from a validated document: the model (dynamics config, then expression systems, connections,
//! stores and watchers), the event list, the request, the oracle and the handlers; then every variable an action
//! or monitor names is checked against the model, so a misspelt name fails here and not mid-run.

use super::action::Action;
use super::doc::{EventSpec, ScenarioDocument};
use super::error::ScenarioError;
use super::expr::{Expr, VarName};
use super::expr_system::build_leaf;
use super::handler::ScenarioHandler;
use super::monitor::ScenarioMonitor;
use super::native::ScenarioRegistry;
use super::oracle::RunOracle;
use super::vars::{read_var, write_var};
use crate::Xoshiro256StarStar;
use crate::clock::SimulationClock;
use crate::event::SimEvent;
use crate::fel::FutureEventList;
use crate::hybrid::{HybridRunRequest, HybridSimulation};
use crate::time::VirtualTime;
use sarita_sim_dynamics::{DynError, Model, Registry, Simulation};

/// Everything a run is made of.
pub(crate) struct Built {
    pub(crate) hybrid: HybridSimulation,
    pub(crate) handler: ScenarioHandler,
    pub(crate) request: HybridRunRequest,
    pub(crate) oracle: RunOracle,
    pub(crate) monitors: Vec<ScenarioMonitor>,
}

fn invalid(path: impl Into<String>, kind: &'static str, e: impl ToString) -> ScenarioError {
    ScenarioError::invalid(path, kind, e.to_string())
}

fn time(us: u64, path: &str) -> Result<VirtualTime, ScenarioError> {
    VirtualTime::from_micros(us).map_err(|e| invalid(path, "time_out_of_range", e))
}

fn dyn_kind(e: &DynError) -> &'static str {
    match e {
        DynError::UnknownSystem(_) => "unknown_system",
        DynError::UnknownVariable(_) => "unknown_variable",
        _ => "model",
    }
}

fn build_model(doc: &ScenarioDocument, registry: &Registry) -> Result<Simulation, ScenarioError> {
    let mut sim = Simulation::new();
    sim.load_config_json(&doc.model.to_string(), registry)
        .map_err(|e| invalid("model", "model", e))?;
    let m = sim.model_mut();
    for (i, spec) in doc.expression_systems.iter().enumerate() {
        let path = format!("expression_systems[{i}]");
        let id = m.insert_leaf(build_leaf(spec, &path)?);
        m.add_root(id, Some(&spec.name))
            .map_err(|e| invalid(format!("{path}.name"), "duplicate_system", e))?;
        for (k, name) in spec.stores.iter().enumerate() {
            m.store(id, name)
                .map_err(|e| invalid(format!("{path}.stores[{k}]"), "unknown_variable", e))?;
        }
    }
    for (i, c) in doc.connections.iter().enumerate() {
        let path = format!("connections[{i}]");
        let from = m
            .find(&c.from)
            .map_err(|e| invalid(format!("{path}.from"), "unknown_system", e))?;
        let to = m
            .find(&c.to)
            .map_err(|e| invalid(format!("{path}.to"), "unknown_system", e))?;
        let made = match c.element {
            Some(k) => m.connect_element(from, &c.output, to, &c.input, k),
            None => m.connect(from, &c.output, to, &c.input),
        };
        made.map_err(|e| invalid(&path, "invalid_connection", e))?;
    }
    for (i, rule) in doc.on_state_event.iter().enumerate() {
        let path = format!("on_state_event[{i}].watch");
        let w = &rule.watch;
        let id = m
            .find(&w.system)
            .map_err(|e| invalid(format!("{path}.system"), "unknown_system", e))?;
        let leaf = m
            .leaf_mut(id)
            .map_err(|e| invalid(format!("{path}.system"), "unknown_system", e))?;
        let added = match (w.below, w.above) {
            (Some(level), _) => leaf.add_break_smaller(&w.variable, level.get()),
            (None, Some(level)) => leaf.add_break_greater(&w.variable, level.get()),
            (None, None) => Ok(()),
        };
        added.map_err(|e| invalid(format!("{path}.variable"), dyn_kind(&e), e))?;
    }
    for (i, init) in doc.initial.iter().enumerate() {
        let path = format!("initial[{i}].target");
        if let Err(e) = write_var(sim.model_mut(), &init.target, init.value.get()) {
            let kind = match &init.target.system {
                Some(p) if sim.model().find(p).is_err() => "unknown_system",
                _ => "unknown_variable",
            };
            return Err(invalid(path, kind, e));
        }
    }
    Ok(sim)
}

fn event(spec: &EventSpec) -> SimEvent {
    match (&spec.values, &spec.description) {
        (Some(values), _) => {
            let values: Vec<f64> = values.iter().map(|v| v.get()).collect();
            SimEvent::with_values(spec.tag.as_str(), &values)
        }
        (None, Some(d)) => SimEvent::new(spec.tag.as_str(), d.as_str()),
        (None, None) => SimEvent::tagged(spec.tag.as_str()),
    }
}

/// Checks that every variable named in `expr` (found at `path`) exists in `model`.
pub(crate) fn check_vars(model: &Model, expr: &Expr, path: &str) -> Result<(), ScenarioError> {
    expr.walk(path, &mut |node, at| match node {
        Expr::Var(v) => check_var(model, v, at),
        _ => Ok(()),
    })
}

fn check_var(model: &Model, v: &VarName, at: &str) -> Result<(), ScenarioError> {
    read_var(model, v, None).map(|_| ()).map_err(|e| {
        let kind = match &v.system {
            Some(path) if model.find(path).is_err() => "unknown_system",
            _ => "unknown_variable",
        };
        invalid(at, kind, e)
    })
}

fn check_action_vars(
    model: &Model,
    natives: &ScenarioRegistry,
    actions: &[Action],
    path: &str,
) -> Result<(), ScenarioError> {
    for (i, action) in actions.iter().enumerate() {
        let at = format!("{path}[{i}]");
        match action {
            Action::Set(s) => {
                check_var(model, &s.target, &format!("{at}.set.target"))?;
                check_vars(model, &s.value, &format!("{at}.set.value"))?;
            }
            Action::Schedule(s) => {
                if let Some(d) = &s.delay_s {
                    check_vars(model, d, &format!("{at}.schedule.delay_s"))?;
                }
                for (k, v) in s.values.iter().flatten().enumerate() {
                    check_vars(model, v, &format!("{at}.schedule.values[{k}]"))?;
                }
            }
            Action::Bernoulli(b) => {
                check_vars(model, &b.p, &format!("{at}.bernoulli.p"))?;
                check_action_vars(model, natives, &b.then, &format!("{at}.bernoulli.then"))?;
                check_action_vars(
                    model,
                    natives,
                    &b.otherwise,
                    &format!("{at}.bernoulli.else"),
                )?;
            }
            Action::Uniform(u) => {
                for (k, branch) in u.branches.iter().enumerate() {
                    check_action_vars(
                        model,
                        natives,
                        branch,
                        &format!("{at}.uniform.branches[{k}]"),
                    )?;
                }
            }
            Action::Native(n) => {
                if natives.action(&n.name).is_none() {
                    return Err(invalid(
                        format!("{at}.native.name"),
                        "unknown_native",
                        format!("no native action '{}' is registered", n.name),
                    ));
                }
                for (k, a) in n.args.iter().enumerate() {
                    check_vars(model, a, &format!("{at}.native.args[{k}]"))?;
                }
            }
            Action::Cancel(_) | Action::Stop => {}
        }
    }
    Ok(())
}

/// Builds a monitor and checks its signals' variables against `model`.
pub(crate) fn build_monitor(
    model: &Model,
    doc: super::monitor_doc::MonitorDocument,
    path: &str,
) -> Result<ScenarioMonitor, ScenarioError> {
    let p = |rest: String| {
        if path.is_empty() {
            rest
        } else {
            format!("{path}.{rest}")
        }
    };
    for (i, s) in doc.signals.iter().enumerate() {
        super::validate::check_expr(
            &s.value,
            &p(format!("signals[{i}].value")),
            super::validate::Ctx::Projection,
            &Default::default(),
        )?;
        check_vars(model, &s.value, &p(format!("signals[{i}].value")))?;
    }
    ScenarioMonitor::new(doc, path)
}

/// Builds a validated document with `registry` (systems and native actions).
pub(crate) fn build(
    doc: &ScenarioDocument,
    registry: &ScenarioRegistry,
) -> Result<Built, ScenarioError> {
    let sim = build_model(doc, &registry.systems)?;
    let model = sim.model();
    for (tag, actions) in &doc.on_event {
        check_action_vars(model, registry, actions, &format!("on_event.{tag}"))?;
    }
    for (i, rule) in doc.on_state_event.iter().enumerate() {
        check_action_vars(
            model,
            registry,
            &rule.actions,
            &format!("on_state_event[{i}].actions"),
        )?;
    }
    check_action_vars(model, registry, &doc.on_discrete_step, "on_discrete_step")?;
    let mut monitors = Vec::new();
    for (i, m) in doc.monitors.iter().enumerate() {
        monitors.push(build_monitor(model, m.clone(), &format!("monitors[{i}]"))?);
    }
    let run = &doc.run;
    let clock = match run.max_duration_us {
        Some(us) => SimulationClock::with_max_duration(time(us, "run.max_duration_us")?),
        None => SimulationClock::new(),
    };
    let mut fel = FutureEventList::new();
    for (i, e) in doc.events.iter().enumerate() {
        fel.schedule(
            time(e.at_us, &format!("events[{i}].at_us"))?,
            e.priority,
            event(e),
        );
    }
    let mut hybrid = HybridSimulation::new(sim, clock, fel);
    if let Some(limit) = run.same_instant_limit {
        hybrid.same_instant_limit = limit;
    }
    let mut request = HybridRunRequest::new(
        time(run.until_us, "run.until_us")?,
        time(run.sample_interval_us, "run.sample_interval_us")?,
    )
    .with_solver(run.solver.solver());
    if let Some(us) = run.keyframe_interval_us {
        request = request.with_keyframes(time(us, "run.keyframe_interval_us")?);
    }
    let rules = doc
        .on_state_event
        .iter()
        .map(|r| (r.watch.source(), r.actions.clone()))
        .collect();
    let handler = ScenarioHandler::new(doc.on_event.clone(), rules, doc.on_discrete_step.clone())
        .with_natives(registry.actions().clone());
    Ok(Built {
        hybrid,
        handler,
        request,
        oracle: RunOracle::Seeded(Xoshiro256StarStar::new(run.seed)),
        monitors,
    })
}
