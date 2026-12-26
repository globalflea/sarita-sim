// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Trajectory recording and results. Each
//! system owns one [`Store`]; it reads only that system's own variable sets, through `(set, handle)` pairs resolved
//! when the variable is stored.
//!
//! Layout: one contiguous `Vec<f64>` per stored variable, sample-major (`shape.len()` values per sample, matrices
//! row-major), so a series is a `&[f64]` without copying and a sample costs amortised growth only. A variable stored
//! after samples were taken gets NaN for those samples at registration, which gives what Swift's query-time
//! padding gives (`scalarSeries`, `vectorSeries`, `matrixSeries`) and keeps every series aligned
//! with `times()` (also after a snapshot rewind, where Swift misaligns).

use crate::access::node_set;
use crate::error::DynError;
use crate::math::swift_max;
use crate::model::{Node, SetKind};
use crate::vars::{Shape, VarKind, VarRef};

#[derive(Clone, Debug)]
struct Series {
    name: String,
    set: SetKind,
    var: VarRef,
    /// Shape when stored (Swift `vectorLengths` / `matrixDimensions`); every sample has this many values.
    shape: Shape,
    data: Vec<f64>,
}

/// Recorded samples of one system (Swift `storeHandler` and `res`).
#[derive(Clone, Debug, Default)]
pub struct Store {
    /// Scalars, vectors and matrices, each in registration order (Swift `scalarOrder`, `vectorOrder`,
    /// `matrixOrder`; a name may be stored once per kind, as Swift keeps one dictionary per kind).
    series: Vec<Series>,
    /// Names in `store` call order without repeats (Swift `stores`).
    stores: Vec<String>,
    time: Vec<f64>,
    interval: f64,
    next_time: f64,
}

fn unknown(name: &str) -> DynError {
    DynError::UnknownVariable(format!("No stored {name} in system"))
}

impl Store {
    pub(crate) fn add(&mut self, name: &str, set: SetKind, var: VarRef, shape: Shape) {
        let kind = shape.kind();
        if !self.series.iter().any(|s| s.name == name && s.shape.kind() == kind) {
            let mut data = Vec::with_capacity(self.time.capacity().saturating_mul(shape.len()));
            data.resize(self.time.len().saturating_mul(shape.len()), f64::NAN);
            self.series.push(Series {
                name: name.to_string(),
                set,
                var,
                shape,
                data,
            });
        }
        if !self.stores.iter().any(|n| n == name) {
            self.stores.push(name.to_string());
        }
    }

    /// Sets the minimum interval between samples, negative clamped to 0 (Swift `setStoreInterval`).
    pub fn set_interval(&mut self, interval: f64) {
        self.interval = swift_max(0.0, interval);
    }

    /// Minimum interval between samples (Swift `storeInterval`; 0 until set).
    pub fn interval(&self) -> f64 {
        self.interval
    }

    /// Next time eligible for a sample when an interval is set (Swift `nextStoreTime`; 0 initially).
    pub fn next_time(&self) -> f64 {
        self.next_time
    }

    /// Reserves room for `additional` more samples in the time column and every series (C interface, long runs).
    pub fn reserve(&mut self, additional: usize) {
        self.time.reserve(additional);
        for s in &mut self.series {
            s.data.reserve(additional.saturating_mul(s.shape.len()));
        }
    }

    /// Samples the time column can hold without reallocating.
    pub fn capacity(&self) -> usize {
        self.time.capacity()
    }

    /// `StoreHandler::doStoreStep` parity: skips a time not after the last sample
    /// (the sample at a run boundary is stored once), honours the interval, then appends every series. A variable whose
    /// kind changed since it was stored reads as NaN (Swift's `try?` fallback); one whose length or shape changed
    /// also reads as NaN here, where Swift would append a sample of the new size.
    pub(crate) fn record_if_due(&mut self, time: f64, node: &Node) {
        if let Some(&last) = self.time.last()
            && time <= last + 1e-12
        {
            return;
        }
        if self.interval > 0.0 {
            if time < self.next_time - 1e-12 {
                return;
            }
            if (time - self.next_time).abs() <= 1e-9 {
                self.next_time += self.interval;
            } else {
                self.next_time = time + self.interval;
            }
        }
        self.time.push(time);
        for s in &mut self.series {
            let values = node_set(node, s.set).filter(|set| set.shape(s.var) == Some(s.shape));
            match values {
                Some(set) => s.data.extend_from_slice(set.values(s.var)),
                None => s.data.resize(s.data.len() + s.shape.len(), f64::NAN),
            }
        }
    }

    /// Sample times (Swift `res.time`, `timeHistory`).
    pub fn times(&self) -> &[f64] {
        &self.time
    }

    /// Number of samples (Swift `storeSize`).
    pub fn len(&self) -> usize {
        self.time.len()
    }

    /// Whether no sample was taken.
    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    /// Whether `name` is stored (any kind).
    pub fn contains(&self, name: &str) -> bool {
        self.series.iter().any(|s| s.name == name)
    }

    /// Names passed to `store`, in call order without repeats (Swift `stores`).
    pub fn stores(&self) -> &[String] {
        &self.stores
    }

    fn of(&self, kind: VarKind) -> impl Iterator<Item = &Series> {
        self.series.iter().filter(move |s| s.shape.kind() == kind)
    }

    fn find(&self, name: &str, kind: VarKind) -> Result<&Series, DynError> {
        self.of(kind).find(|s| s.name == name).ok_or_else(|| unknown(name))
    }

    /// Stored scalar and vector names, scalars first, each in registration order (Swift `storeNames`).
    pub fn store_names(&self) -> impl Iterator<Item = &str> {
        self.of(VarKind::Scalar)
            .chain(self.of(VarKind::Vector))
            .map(|s| s.name.as_str())
    }

    /// Stored matrix names in registration order (Swift `storeMatrixNames`).
    pub fn store_matrix_names(&self) -> impl Iterator<Item = &str> {
        self.of(VarKind::Matrix).map(|s| s.name.as_str())
    }

    /// `time`, then [`Store::store_names`], then [`Store::store_matrix_names`] (Swift `res.allNames`).
    pub fn all_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once("time")
            .chain(self.store_names())
            .chain(self.store_matrix_names())
    }

    /// Values per sample of a stored scalar (1) or vector (its length) (Swift `storeColumns`).
    pub fn columns(&self, name: &str) -> Option<usize> {
        if self.find(name, VarKind::Scalar).is_ok() {
            return Some(1);
        }
        self.find(name, VarKind::Vector).ok().map(|s| s.shape.len())
    }

    /// `(rows, cols)` of a stored matrix (Swift `storeRowColumns`).
    pub fn row_columns(&self, name: &str) -> Option<(usize, usize)> {
        match self.find(name, VarKind::Matrix).ok()?.shape {
            Shape::Matrix(r, c) => Some((r, c)),
            _ => None,
        }
    }

    /// A scalar series, one value per sample, NaN before it was stored; `time` gives [`Store::times`] (Swift
    /// `res.scalar`, `scalarSeries`).
    pub fn series(&self, name: &str) -> Result<&[f64], DynError> {
        if name == "time" {
            return Ok(&self.time);
        }
        Ok(&self.find(name, VarKind::Scalar)?.data)
    }

    /// A vector series, sample-major: `columns(name)` values per sample (Swift `vectorSeries` flattened).
    pub fn vector_series(&self, name: &str) -> Result<&[f64], DynError> {
        Ok(&self.find(name, VarKind::Vector)?.data)
    }

    /// A matrix series, sample-major, each sample a row-major `rows × cols` block (Swift `matrixSeries` flattened).
    pub fn matrix_series(&self, name: &str) -> Result<&[f64], DynError> {
        Ok(&self.find(name, VarKind::Matrix)?.data)
    }

    /// A vector series as `[sample][column]` (Swift `res.vector`; copies).
    pub fn vector_rows(&self, name: &str) -> Result<Vec<Vec<f64>>, DynError> {
        let s = self.find(name, VarKind::Vector)?;
        Ok(split(&s.data, s.shape.len(), self.time.len()))
    }

    /// A matrix series as `[sample][row][column]` (Swift `res.matrix`; copies).
    pub fn matrices(&self, name: &str) -> Result<Vec<Vec<Vec<f64>>>, DynError> {
        let s = self.find(name, VarKind::Matrix)?;
        let (rows, cols) = match s.shape {
            Shape::Matrix(r, c) => (r, c),
            _ => (0, 0),
        };
        let samples = split(&s.data, s.shape.len(), self.time.len());
        Ok(samples.iter().map(|m| split(m, cols, rows)).collect())
    }

    /// `(history length, interval, next store time)`, for a snapshot.
    pub(crate) fn position(&self) -> (usize, f64, f64) {
        (self.time.len(), self.interval, self.next_time)
    }

    /// Truncates every history to `len` samples and restores the schedule.
    pub(crate) fn rewind(&mut self, len: usize, interval: f64, next_time: f64) -> Result<(), DynError> {
        if len > self.time.len() {
            return Err(DynError::InvalidConfiguration(format!(
                "Store holds {} samples, snapshot expects {len}",
                self.time.len()
            )));
        }
        self.time.truncate(len);
        for s in &mut self.series {
            s.data.truncate(len.saturating_mul(s.shape.len()));
        }
        self.interval = interval;
        self.next_time = next_time;
        Ok(())
    }
}

/// `count` chunks of `width` values (empty chunks when `width == 0`).
fn split(flat: &[f64], width: usize, count: usize) -> Vec<Vec<f64>> {
    (0..count)
        .map(|i| {
            flat.get(i * width..(i + 1) * width)
                .map_or_else(Vec::new, <[f64]>::to_vec)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Node;
    use crate::system::{BareSystem, LeafSystem};

    #[test]
    fn long_run_grows_amortised() {
        let mut leaf = LeafSystem::new(|_| BareSystem);
        let x = leaf.data_mut().outputs.register_scalar("x", 1.0, "");
        let v = leaf.data_mut().outputs.register_vector("v", 3, &[1.0, 2.0, 3.0], "");
        let node = Node::Leaf(leaf);
        let mut store = Store::default();
        store.add("x", SetKind::Outputs, x, Shape::Scalar);
        store.add("v", SetKind::Outputs, v, Shape::Vector(3));
        let (mut grows, mut cap) = (0, store.capacity());
        for k in 0..100_000 {
            store.record_if_due(f64::from(k) * 0.01, &node);
            if store.capacity() != cap {
                grows += 1;
                cap = store.capacity();
            }
        }
        assert_eq!(store.len(), 100_000);
        assert!(grows <= 20, "{grows} reallocations of the time column");
        assert_eq!(store.vector_series("v").map(<[f64]>::len), Ok(300_000));
    }
}
