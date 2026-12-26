// Copyright (c) 2026 the Sarita project authors

//! Validation of a monitor document: schema, names, where each expression term may appear, boundedness.

use super::error::ScenarioError;
use super::monitor_doc::{FormulaDoc, MonitorDocument};
use super::validate::{Ctx, check_expr, check_schema, check_time};
use std::collections::BTreeSet;

type Res = Result<(), ScenarioError>;

/// Validates a monitor document found at `path` (empty: a document of its own).
pub(crate) fn check_monitor(doc: &MonitorDocument, path: &str) -> Res {
    let p = |rest: &str| {
        if path.is_empty() {
            rest.to_string()
        } else {
            format!("{path}.{rest}")
        }
    };
    check_schema(doc.schema, &p("schema"))?;
    if doc.name.is_empty() {
        return Err(ScenarioError::invalid(
            p("name"),
            "empty_name",
            "a monitor needs a name",
        ));
    }
    unique(
        doc.signals.iter().map(|s| s.name.as_str()),
        &p("signals"),
        "duplicate_signal",
    )?;
    let none = BTreeSet::new();
    for (i, s) in doc.signals.iter().enumerate() {
        check_expr(
            &s.value,
            &p(&format!("signals[{i}].value")),
            Ctx::Projection,
            &none,
        )?;
    }
    let signals: BTreeSet<&str> = doc.signals.iter().map(|s| s.name.as_str()).collect();
    for (i, atom) in doc.invariants.iter().enumerate() {
        for (key, e) in atom.expressions() {
            check_expr(
                e,
                &p(&format!("invariants[{i}].{key}")),
                Ctx::Atom,
                &signals,
            )?;
        }
    }
    for (i, f) in doc.formulas.iter().enumerate() {
        check_formula(&f.formula, &p(&format!("formulas[{i}].formula")), &signals)?;
    }
    Ok(())
}

fn check_formula(f: &FormulaDoc, path: &str, signals: &BTreeSet<&str>) -> Res {
    let sub = |g: &FormulaDoc, key: &str| check_formula(g, &format!("{path}.{key}"), signals);
    match f {
        FormulaDoc::Atom { atom } => {
            for (key, e) in atom.expressions() {
                check_expr(e, &format!("{path}.atom.{key}"), Ctx::Atom, signals)?;
            }
            Ok(())
        }
        FormulaDoc::Always { .. }
        | FormulaDoc::Eventually { .. }
        | FormulaDoc::Until { .. }
        | FormulaDoc::WeakUntil { .. } => Err(ScenarioError::invalid(
            path,
            "unbounded_formula",
            "the online monitor decides bounded formulas only (no always, eventually, until, weak_until)",
        )),
        FormulaDoc::Not { f } | FormulaDoc::Next { f } | FormulaDoc::WeakNext { f } => sub(f, "f"),
        FormulaDoc::AlwaysWithin { d_us, f } | FormulaDoc::EventuallyWithin { d_us, f } => {
            check_time(*d_us, &format!("{path}.d_us"))?;
            sub(f, "f")
        }
        FormulaDoc::And { l, r } | FormulaDoc::Or { l, r } | FormulaDoc::Implies { l, r } => {
            sub(l, "l")?;
            sub(r, "r")
        }
    }
}

/// Checks that `names` (found at `path[i]`) are non-empty and distinct; a repeat is `kind`.
pub(crate) fn unique<'a>(
    names: impl Iterator<Item = &'a str>,
    path: &str,
    kind: &'static str,
) -> Res {
    let mut seen = BTreeSet::new();
    for (i, name) in names.enumerate() {
        if name.is_empty() {
            return Err(ScenarioError::invalid(
                format!("{path}[{i}]"),
                "empty_name",
                "a name must not be empty",
            ));
        }
        if !seen.insert(name) {
            return Err(ScenarioError::invalid(
                format!("{path}[{i}]"),
                kind,
                format!("'{name}' appears twice"),
            ));
        }
    }
    Ok(())
}
