// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Threshold watchers: a leaf watches a scalar output
//! or state (outputs first, then states, as `CommonSystemImpl.cpp:313-319`) and fires when it goes above
//! (`add_break_greater`) or below (`add_break_smaller`) a threshold. In `simulate` every system is compared after
//! every observation, all of them, each consuming the watchers that fired; any firing ends the run. The
//! hybrid horizon reads the levels without consuming them ([`LeafData::append_watcher_levels`]).
//!
//! A watcher keeps the set and the handle it resolved at registration and reads by handle, which is Swift's
//! by-name read on the same set (a name keeps its slot for life): a variable no longer scalar reads as NaN, so the
//! watcher never fires, as Swift's `(try? getScalar(name)) ?? .nan`.

use crate::error::DynError;
use crate::leaf::LeafData;
use crate::model::{Model, Node, SystemId};
use crate::snapshot::{ExactF64, WatcherSnapshot};
use crate::vars::{VarKey, VarKind, VarRef, VariableSet};

/// Which set a watcher reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchedSet {
    Outputs,
    States,
}

/// One registered watcher (Swift `SimComparisonHandler.Watcher`).
#[derive(Clone, Debug, PartialEq)]
struct Watcher {
    variable: String,
    set: WatchedSet,
    var: VarRef,
    threshold: f64,
    is_greater: bool,
}

/// The watchers of one leaf, in registration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watchers {
    list: Vec<Watcher>,
}

impl Watchers {
    /// Number of registered watchers (Swift `watcherCount`).
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether none is registered.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Watcher `index` as `(variable, threshold, is_greater)` (Swift `watcherDescription`), `None` out of range.
    pub fn description(&self, index: usize) -> Option<(&str, f64, bool)> {
        self.list
            .get(index)
            .map(|w| (w.variable.as_str(), w.threshold, w.is_greater))
    }

    /// The watchers as snapshot records (Swift `snapshot`).
    pub fn snapshot(&self) -> Vec<WatcherSnapshot> {
        self.list
            .iter()
            .map(|w| WatcherSnapshot {
                variable: w.variable.clone(),
                threshold: ExactF64::new(w.threshold),
                is_greater: w.is_greater,
            })
            .collect()
    }
}

/// Swift `registerWatcher`'s resolution: a scalar output, else a scalar state.
fn resolve(d: &LeafData, name: &str) -> Result<(WatchedSet, VarRef), DynError> {
    for (which, set) in [(WatchedSet::Outputs, &d.outputs), (WatchedSet::States, &d.states)] {
        if set.kind(name) == Some(VarKind::Scalar) {
            return Ok((which, name.locate(set)?));
        }
    }
    Err(DynError::UnknownVariable(format!(
        "Could not find scalar state or output '{name}' for break comparison"
    )))
}

fn read(d: &LeafData, w: &Watcher) -> f64 {
    let set: &VariableSet = match w.set {
        WatchedSet::Outputs => &d.outputs,
        WatchedSet::States => &d.states,
    };
    set.get_scalar(w.var).unwrap_or(f64::NAN)
}

/// Swift `Watcher.test()`: `value > threshold` or `value < threshold` (NaN never fires).
fn test(d: &LeafData, w: &Watcher) -> bool {
    let value = read(d, w);
    if w.is_greater {
        value > w.threshold
    } else {
        value < w.threshold
    }
}

impl LeafData {
    fn register_watcher(&mut self, name: &str, threshold: f64, is_greater: bool) -> Result<(), DynError> {
        let (set, var) = resolve(self, name)?;
        self.watchers.list.push(Watcher {
            variable: name.to_string(),
            set,
            var,
            threshold,
            is_greater,
        });
        Ok(())
    }

    /// Fires when scalar output or state `name` exceeds `value` (Swift `addBreakGreater`).
    pub fn add_break_greater(&mut self, name: &str, value: f64) -> Result<(), DynError> {
        self.register_watcher(name, value, true)
    }

    /// Fires when scalar output or state `name` falls below `value`.
    pub fn add_break_smaller(&mut self, name: &str, value: f64) -> Result<(), DynError> {
        self.register_watcher(name, value, false)
    }

    /// The registered watchers (Swift `comparisons`).
    pub fn watchers(&self) -> &Watchers {
        &self.watchers
    }

    /// Evaluates every watcher, removes those that fired and returns whether any did (Swift `doComparison`).
    pub fn do_comparison(&mut self) -> bool {
        let mut list = std::mem::take(&mut self.watchers.list);
        let before = list.len();
        list.retain(|w| !test(self, w));
        let fired = list.len() != before;
        self.watchers.list = list;
        fired
    }

    /// Appends each watcher's level (`true`: crossed) without consuming any (Swift `appendLevels`).
    pub fn append_watcher_levels(&self, levels: &mut Vec<bool>) {
        for w in &self.watchers.list {
            levels.push(test(self, w));
        }
    }

    /// Whether every record names a scalar output or state of this leaf (restore checks this before applying).
    pub(crate) fn watchers_resolve(&self, records: &[WatcherSnapshot]) -> bool {
        records.iter().all(|w| resolve(self, &w.variable).is_ok())
    }

    /// Replaces the watchers with `records`, resolving each again (Swift `restore(from:)`).
    pub fn restore_watchers(&mut self, records: &[WatcherSnapshot]) -> Result<(), DynError> {
        if !self.watchers_resolve(records) {
            return Err(DynError::UnknownVariable(
                "Could not find scalar state or output for break comparison".to_string(),
            ));
        }
        self.watchers.list.clear();
        for w in records {
            self.register_watcher(&w.variable, w.threshold.value(), w.is_greater)?;
        }
        Ok(())
    }
}

impl Model {
    /// Swift `doComparison()` on system `id`: a leaf compares its own watchers; a composite every child in order
    /// (discrete ones too), every child evaluated even after one fired.
    pub fn do_comparison(&mut self, id: SystemId) -> Result<bool, DynError> {
        if let Node::Leaf(l) = &mut self.entry_mut(id)?.node {
            return Ok(l.data_mut().do_comparison());
        }
        let mut fired = false;
        let mut i = 0;
        while let Some(child) = self.child_at(id, i) {
            if self.do_comparison(child)? {
                fired = true;
            }
            i += 1;
        }
        Ok(fired)
    }
}
