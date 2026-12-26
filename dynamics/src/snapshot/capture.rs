// Copyright (c) 2026 the Sarita project authors

//! [`Simulation::snapshot`] and [`Simulation::restore`]. Restore first
//! checks the snapshot against the model as a whole (the model fingerprint: the same paths, every variable of every
//! set with the same kind and shape, every parameter with the same kind, every watcher on a scalar output or state,
//! no more stored samples than the stores hold) and changes nothing if any check fails; Swift checks system by
//! system while applying and can stop half-way. It then applies in Swift's order (watchers after the
//! parameters) and does not rerun `pre_sim`.

use std::collections::BTreeSet;

use super::{ExactF64, ParameterValues, SimSnapshot, StoreSnapshot, SystemSnapshot, VariableValues, exact, values};
use crate::error::DynError;
use crate::model::{Model, SetKind, SystemId};
use crate::params::{ParKind, ParameterSet};
use crate::sim::Simulation;
use crate::vars::VariableSet;

fn capture_set(set: &VariableSet) -> Result<VariableValues, DynError> {
    let mut v = VariableValues::default();
    for name in set.scalar_names() {
        v.scalars.insert(name.to_string(), ExactF64::new(set.get_scalar(name)?));
    }
    for name in set.vector_names() {
        v.vectors.insert(name.to_string(), exact(set.get_vector(name)?));
    }
    for name in set.matrix_names() {
        let rows = set.matrix_rows(name)?;
        v.matrices
            .insert(name.to_string(), rows.iter().map(|r| exact(r)).collect());
    }
    Ok(v)
}

fn capture_pars(p: &ParameterSet) -> Result<ParameterValues, DynError> {
    let mut v = ParameterValues::default();
    for name in p.all_names() {
        let key = name.to_string();
        match p.kind(name) {
            Some(ParKind::String) => drop(v.strings.insert(key, p.get_string(name)?.to_string())),
            Some(ParKind::Vector) => drop(v.vectors.insert(key, exact(p.get_vector(name)?))),
            Some(ParKind::Matrix) => {
                let rows = p.get_matrix(name)?.iter().map(|r| exact(r)).collect();
                v.matrices.insert(key, rows);
            }
            Some(ParKind::Map) => {
                let m = p.get_map(name)?.iter().map(|(k, x)| (k.clone(), ExactF64::new(*x)));
                v.maps.insert(key, m.collect());
            }
            Some(ParKind::VectorMap) => {
                let m = p.get_vector_map(name)?.iter().map(|(k, x)| (k.clone(), exact(x)));
                v.vector_maps.insert(key, m.collect());
            }
            None => {}
        }
    }
    Ok(v)
}

fn capture(m: &Model, id: SystemId) -> Result<SystemSnapshot, DynError> {
    let (len, interval, next) = m.results(id)?.position();
    let mut s = SystemSnapshot {
        inputs: capture_set(m.set(id, SetKind::Inputs)?)?,
        outputs: capture_set(m.set(id, SetKind::Outputs)?)?,
        store: StoreSnapshot {
            history_length: len,
            store_interval: ExactF64::new(interval),
            next_store_time: ExactF64::new(next),
        },
        ..SystemSnapshot::default()
    };
    if let Ok(leaf) = m.leaf(id) {
        s.states = capture_set(&leaf.states)?;
        s.ders = capture_set(&leaf.ders)?;
        s.parameters = capture_pars(&leaf.pars)?;
        s.watchers = leaf.watchers().snapshot();
        s.next_update_time = Some(ExactF64::new(leaf.next_update()));
    }
    Ok(s)
}

fn same_keys<'a, V>(names: impl Iterator<Item = &'a str>, map: &std::collections::BTreeMap<String, V>) -> bool {
    names.collect::<BTreeSet<_>>() == map.keys().map(String::as_str).collect::<BTreeSet<_>>()
}

/// Same names per kind (Swift's check) and the same shapes (Swift fails on those while applying).
fn set_matches(set: &VariableSet, v: &VariableValues) -> bool {
    same_keys(set.scalar_names(), &v.scalars)
        && same_keys(set.vector_names(), &v.vectors)
        && same_keys(set.matrix_names(), &v.matrices)
        && v.vectors.iter().all(|(n, x)| set.vector_count(n) == Some(x.len()))
        && v.matrices.iter().all(|(n, rows)| {
            set.matrix_dimensions(n)
                .is_some_and(|(r, c)| rows.len() == r && rows.iter().all(|row| row.len() == c))
        })
}

fn pars_match(p: &ParameterSet, v: &ParameterValues) -> bool {
    let of = |k: ParKind| p.all_names().filter(move |n| p.kind(n) == Some(k));
    same_keys(of(ParKind::String), &v.strings)
        && same_keys(of(ParKind::Vector), &v.vectors)
        && same_keys(of(ParKind::Matrix), &v.matrices)
        && same_keys(of(ParKind::Map), &v.maps)
        && same_keys(of(ParKind::VectorMap), &v.vector_maps)
}

fn check(m: &Model, id: SystemId, s: &SystemSnapshot) -> bool {
    let ports = [SetKind::Inputs, SetKind::Outputs]
        .into_iter()
        .zip([&s.inputs, &s.outputs])
        .all(|(k, v)| m.set(id, k).is_ok_and(|set| set_matches(set, v)));
    let store = m.results(id).is_ok_and(|r| s.store.history_length <= r.len());
    let leaf = match m.leaf(id) {
        Ok(l) => {
            set_matches(&l.states, &s.states)
                && set_matches(&l.ders, &s.ders)
                && pars_match(&l.pars, &s.parameters)
                && l.watchers_resolve(&s.watchers)
        }
        Err(_) => s.watchers.is_empty(), // Swift restores only the ports and the store of a composite
    };
    ports && store && leaf
}

fn apply_set(set: &mut VariableSet, v: &VariableValues) -> Result<(), DynError> {
    for (name, x) in &v.scalars {
        set.set_scalar(name, x.value())?;
    }
    for (name, x) in &v.vectors {
        set.set_vector(name, &values(x))?;
    }
    for (name, rows) in &v.matrices {
        let rows: Vec<Vec<f64>> = rows.iter().map(|r| values(r)).collect();
        set.set_matrix_rows(name, &rows)?;
    }
    Ok(())
}

fn apply_pars(p: &mut ParameterSet, v: &ParameterValues) -> Result<(), DynError> {
    for (name, x) in &v.strings {
        p.set_string(name, x)?;
    }
    for (name, x) in &v.vectors {
        p.set_vector(name, &values(x))?;
    }
    for (name, rows) in &v.matrices {
        p.set_matrix(name, &rows.iter().map(|r| values(r)).collect::<Vec<_>>())?;
    }
    for (name, x) in &v.maps {
        p.set_map(name, x.iter().map(|(k, e)| (k.clone(), e.value())).collect())?;
    }
    for (name, x) in &v.vector_maps {
        p.set_vector_map(name, x.iter().map(|(k, e)| (k.clone(), values(e))).collect())?;
    }
    Ok(())
}

impl Simulation {
    /// Captures time, `pre_sim` progress and every placed system's variables, parameters, watchers, discrete
    /// schedule and store position (not its samples), keyed by path.
    pub fn snapshot(&self) -> Result<SimSnapshot, DynError> {
        let mut snap = SimSnapshot {
            current_time: ExactF64::new(self.time),
            ..SimSnapshot::default()
        };
        for (path, id) in self.model.visit()? {
            if self.pre_sim_ran(id) {
                snap.pre_sim_completed_paths.push(path.clone());
            }
            snap.systems.insert(path, capture(&self.model, id)?);
        }
        snap.pre_sim_completed_paths.sort();
        Ok(snap)
    }

    /// Restores a snapshot of this same model without reset (no `pre_sim` rerun); histories are truncated to the
    /// snapshot's lengths. A snapshot that does not fit the model (other paths, variables, shapes or parameters,
    /// more samples than stored, or a watcher on no scalar output or state) is `InvalidConfiguration` and leaves the
    /// model untouched.
    pub fn restore(&mut self, snap: &SimSnapshot) -> Result<(), DynError> {
        let placed = self.model.visit()?;
        let paths: BTreeSet<&str> = placed.iter().map(|(p, _)| p.as_str()).collect();
        if paths != snap.systems.keys().map(String::as_str).collect() {
            let theirs: Vec<&String> = snap.systems.keys().collect();
            return Err(DynError::InvalidConfiguration(format!(
                "Snapshot systems {theirs:?} don't match the model's {:?}",
                paths.iter().collect::<Vec<_>>()
            )));
        }
        for (path, id) in &placed {
            let fits = snap.systems.get(path).is_some_and(|s| check(&self.model, *id, s));
            if !fits {
                return Err(DynError::InvalidConfiguration(format!(
                    "Snapshot of '{path}' doesn't match the model"
                )));
            }
        }
        self.pre_sim_done.clear();
        for (path, id) in placed {
            let Some(s) = snap.systems.get(&path) else { continue };
            apply_set(self.model.set_mut(id, SetKind::Inputs)?, &s.inputs)?;
            apply_set(self.model.set_mut(id, SetKind::Outputs)?, &s.outputs)?;
            let st = s.store;
            self.model.results_mut(id)?.rewind(
                st.history_length,
                st.store_interval.value(),
                st.next_store_time.value(),
            )?;
            if let Ok(leaf) = self.model.leaf_mut(id) {
                apply_set(&mut leaf.states, &s.states)?;
                apply_set(&mut leaf.ders, &s.ders)?;
                apply_pars(&mut leaf.pars, &s.parameters)?;
                leaf.restore_watchers(&s.watchers)?;
                if let Some(next) = s.next_update_time {
                    leaf.set_next_update(next.value());
                }
            }
            if snap.pre_sim_completed_paths.contains(&path) {
                self.mark_pre_sim(id);
            }
        }
        self.time = snap.current_time.value();
        Ok(())
    }
}
