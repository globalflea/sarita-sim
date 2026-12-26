// Copyright (c) 2026 the Sarita project authors

//! Validation of a parsed document that needs no model: schemas, times, exclusive fields, where each expression
//! term may appear, duplicates, boundedness. Names of systems and variables are checked when the model is built
//! (`build.rs`). Every error names the JSON path at fault.

use super::SCENARIO_SCHEMA;
use super::action::Action;
use super::doc::ScenarioDocument;
use super::error::ScenarioError;
use super::expr::Expr;
use super::validate_monitor::unique;
use crate::hybrid::STATE_EVENT_TAG;
use crate::time::VirtualTime;
use std::collections::BTreeSet;

type Res = Result<(), ScenarioError>;

/// Where an expression is evaluated, which decides the terms it may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctx {
    /// An action list; `event`: a dispatched event is at hand.
    Handler { event: bool },
    /// The rate or output of an expression system (its own variables only).
    System,
    /// A monitor signal (model variables).
    Projection,
    /// A monitor atom (signals and constants).
    Atom,
}

pub(crate) fn check_schema(schema: u32, path: &str) -> Res {
    if schema == SCENARIO_SCHEMA {
        Ok(())
    } else {
        Err(ScenarioError::invalid(
            path,
            "unsupported_schema",
            format!("schema {schema}, this reader knows {SCENARIO_SCHEMA}"),
        ))
    }
}

pub(crate) fn check_expr(expr: &Expr, path: &str, ctx: Ctx, signals: &BTreeSet<&str>) -> Res {
    expr.walk(path, &mut |node, at| {
        let refuse = |what: &str| {
            Err(ScenarioError::invalid(
                at,
                "term_not_allowed",
                what.to_string(),
            ))
        };
        match (node, ctx) {
            (Expr::Signal(name), Ctx::Atom) if !signals.contains(name.as_str()) => {
                Err(ScenarioError::invalid(
                    at,
                    "unknown_signal",
                    format!("no signal '{name}' in this monitor"),
                ))
            }
            (Expr::Signal(_), Ctx::Atom) => Ok(()),
            (Expr::Signal(_), _) => refuse("signals exist only in monitor atoms"),
            (Expr::EventValue(_) | Expr::EventNumber, Ctx::Handler { event: true }) => Ok(()),
            (Expr::EventValue(_) | Expr::EventNumber, _) => {
                refuse("event terms exist only in event actions")
            }
            (Expr::Var(_) | Expr::Time, Ctx::Atom) => refuse("an atom reads signals only"),
            (Expr::Var(v), Ctx::System) if v.system.is_some() => {
                refuse("an expression system reads its own variables only (omit `system`)")
            }
            (Expr::Var(v), Ctx::Handler { .. } | Ctx::Projection) if v.system.is_none() => Err(
                ScenarioError::invalid(at, "missing_system", "the variable must name its system"),
            ),
            _ => Ok(()),
        }
    })
}

pub(crate) fn check_time(us: u64, path: &str) -> Res {
    VirtualTime::from_micros(us)
        .map(|_| ())
        .map_err(|e| ScenarioError::invalid(path, "time_out_of_range", e.to_string()))
}

fn check_tag(tag: &str, path: &str) -> Res {
    if tag.is_empty() {
        return Err(ScenarioError::invalid(
            path,
            "empty_tag",
            "a tag must not be empty",
        ));
    }
    if tag == STATE_EVENT_TAG {
        return Err(ScenarioError::invalid(
            path,
            "reserved_tag",
            "STATE_EVENT is the bridge's: use on_state_event",
        ));
    }
    Ok(())
}

pub(crate) fn check_actions(actions: &[Action], path: &str, event: bool) -> Res {
    let ctx = Ctx::Handler { event };
    let none = BTreeSet::new();
    for (i, action) in actions.iter().enumerate() {
        let at = format!("{path}[{i}]");
        match action {
            Action::Set(set) => {
                let target = Expr::Var(set.target.clone());
                check_expr(&target, &format!("{at}.set.target"), ctx, &none)?;
                check_expr(&set.value, &format!("{at}.set.value"), ctx, &none)?;
            }
            Action::Schedule(s) => {
                let p = format!("{at}.schedule");
                check_tag(&s.tag, &format!("{p}.tag"))?;
                if s.delay_us.is_some() && s.delay_s.is_some() {
                    return Err(ScenarioError::invalid(
                        &p,
                        "conflicting_delay",
                        "give delay_us or delay_s",
                    ));
                }
                if let Some(us) = s.delay_us {
                    check_time(us, &format!("{p}.delay_us"))?;
                }
                if let Some(d) = &s.delay_s {
                    check_expr(d, &format!("{p}.delay_s"), ctx, &none)?;
                }
                if s.description.is_some() && s.values.is_some() {
                    return Err(ScenarioError::invalid(
                        &p,
                        "values_and_description",
                        "an event carries a description or values, not both",
                    ));
                }
                for (k, v) in s.values.iter().flatten().enumerate() {
                    check_expr(v, &format!("{p}.values[{k}]"), ctx, &none)?;
                }
            }
            Action::Cancel(c) => check_tag(&c.tag, &format!("{at}.cancel.tag"))?,
            Action::Bernoulli(b) => {
                let p = format!("{at}.bernoulli");
                check_expr(&b.p, &format!("{p}.p"), ctx, &none)?;
                check_actions(&b.then, &format!("{p}.then"), event)?;
                check_actions(&b.otherwise, &format!("{p}.else"), event)?;
            }
            Action::Uniform(u) => {
                let p = format!("{at}.uniform");
                if u.branches.is_empty() {
                    return Err(ScenarioError::invalid(
                        &p,
                        "empty_branches",
                        "a uniform choice needs a branch",
                    ));
                }
                for (k, branch) in u.branches.iter().enumerate() {
                    check_actions(branch, &format!("{p}.branches[{k}]"), event)?;
                }
            }
            Action::Native(n) => {
                if n.name.is_empty() {
                    return Err(ScenarioError::invalid(
                        format!("{at}.native.name"),
                        "empty_name",
                        "a native action needs a name",
                    ));
                }
                for (k, a) in n.args.iter().enumerate() {
                    check_expr(a, &format!("{at}.native.args[{k}]"), ctx, &none)?;
                }
            }
            Action::Stop => {}
        }
    }
    Ok(())
}

/// Validates everything that needs no model.
pub(crate) fn check_document(doc: &ScenarioDocument) -> Res {
    check_schema(doc.schema, "schema")?;
    let run = &doc.run;
    check_time(run.until_us, "run.until_us")?;
    for (us, key) in [
        (Some(run.sample_interval_us), "sample_interval_us"),
        (run.keyframe_interval_us, "keyframe_interval_us"),
    ] {
        if us == Some(0) {
            return Err(ScenarioError::invalid(
                format!("run.{key}"),
                "invalid_interval",
                "at least 1 µs",
            ));
        }
        if let Some(us) = us {
            check_time(us, &format!("run.{key}"))?;
        }
    }
    if let Some(us) = run.max_duration_us {
        check_time(us, "run.max_duration_us")?;
    }
    for (i, e) in doc.events.iter().enumerate() {
        check_time(e.at_us, &format!("events[{i}].at_us"))?;
        check_tag(&e.tag, &format!("events[{i}].tag"))?;
        if e.description.is_some() && e.values.is_some() {
            return Err(ScenarioError::invalid(
                format!("events[{i}]"),
                "values_and_description",
                "an event carries a description or values, not both",
            ));
        }
    }
    let none = BTreeSet::new();
    for (i, init) in doc.initial.iter().enumerate() {
        let target = Expr::Var(init.target.clone());
        let ctx = Ctx::Handler { event: false };
        check_expr(&target, &format!("initial[{i}].target"), ctx, &none)?;
    }
    unique(
        doc.expression_systems.iter().map(|s| s.name.as_str()),
        "expression_systems",
        "duplicate_system",
    )?;
    for (i, s) in doc.expression_systems.iter().enumerate() {
        let p = format!("expression_systems[{i}]");
        let names = s
            .states
            .iter()
            .flat_map(|x| [x.name.as_str(), x.der.as_str()]);
        let names = names.chain(s.inputs.iter().map(|x| x.name.as_str()));
        unique(
            names.chain(s.outputs.iter().map(|x| x.name.as_str())),
            &format!("{p}.variables"),
            "duplicate_variable",
        )?;
        unique(
            s.parameters.iter().map(|x| x.name.as_str()),
            &format!("{p}.parameters"),
            "duplicate_parameter",
        )?;
        for (k, st) in s.states.iter().enumerate() {
            check_expr(
                &st.rate,
                &format!("{p}.states[{k}].rate"),
                Ctx::System,
                &none,
            )?;
        }
        for (k, out) in s.outputs.iter().enumerate() {
            check_expr(
                &out.value,
                &format!("{p}.outputs[{k}].value"),
                Ctx::System,
                &none,
            )?;
        }
    }
    for (tag, actions) in &doc.on_event {
        check_tag(tag, &format!("on_event.{tag}"))?;
        check_actions(actions, &format!("on_event.{tag}"), true)?;
    }
    let mut sources = BTreeSet::new();
    for (i, rule) in doc.on_state_event.iter().enumerate() {
        let p = format!("on_state_event[{i}]");
        if rule.watch.below.is_some() == rule.watch.above.is_some() {
            return Err(ScenarioError::invalid(
                format!("{p}.watch"),
                "watch_level",
                "give exactly one of below, above",
            ));
        }
        if !sources.insert(rule.watch.source()) {
            return Err(ScenarioError::invalid(
                format!("{p}.watch"),
                "duplicate_watch",
                format!("a second rule watches {}", rule.watch.source()),
            ));
        }
        check_actions(&rule.actions, &format!("{p}.actions"), true)?;
    }
    check_actions(&doc.on_discrete_step, "on_discrete_step", false)?;
    unique(
        doc.monitors.iter().map(|m| m.name.as_str()),
        "monitors",
        "duplicate_monitor",
    )?;
    for (i, m) in doc.monitors.iter().enumerate() {
        super::validate_monitor::check_monitor(m, &format!("monitors[{i}]"))?;
    }
    Ok(())
}
