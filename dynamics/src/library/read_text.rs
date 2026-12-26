// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! `ReadTextInput` (`ReadTextInput.cpp`): a whitespace
//! separated time table read from the file named by parameter `filename` in `pre_sim`, played out on `column_1` …
//! `column_20`, with two corrections (a missing file leaves the table as it was; a time before the first row
//! gives the first row). The table is model-private (not in snapshots, as Swift).
//!
//! Parsing follows Swift's: lines split at every Unicode newline (`CharacterSet.newlines`), tokens at Unicode white
//! space; a line counts if its first token is a finite number; its values are the following tokens up to 20, cut
//! at the first that is not a finite number; a repeated time replaces the earlier row. One difference: Swift's
//! `Double(String)` also reads hexadecimal floats (`0x1p-3`), Rust's `f64::from_str` does not, so such a token is
//! not a number here.

use std::collections::BTreeMap;

use crate::error::DynError;
use crate::leaf::LeafData;
use crate::system::Dynamics;
use crate::vars::VarRef;

/// Swift `CharacterSet.newlines`: U+000A–U+000D, U+0085, U+2028, U+2029.
fn is_newline(c: char) -> bool {
    matches!(c, '\u{a}'..='\u{d}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// A finite number, or `None` (Swift `Double(token)` followed by `isFinite`).
fn finite(token: &str) -> Option<f64> {
    token.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Sort key in numeric order for finite values, `-0.0` and `0.0` equal (Swift `Dictionary<Double, _>` keys).
fn key(t: f64) -> i64 {
    let bits = (t + 0.0).to_bits() as i64; // `+ 0.0` turns -0.0 into 0.0
    if bits < 0 { bits ^ i64::MAX } else { bits }
}

/// Plays a time table out on 20 scalar outputs.
pub struct ReadTextInput {
    columns: Vec<VarRef>,
    table: Vec<(f64, Vec<f64>)>,
}

impl ReadTextInput {
    /// Swift `ReadTextInput.docs`.
    pub const DOCS: &'static str = "Reads whitespace-delimited time-series columns from a text file.";
    /// Number of output columns (Swift `numberOfColumns`).
    pub const NUMBER_OF_COLUMNS: usize = 20;

    /// Registers the parameter and the outputs on `d` (Swift `init`).
    pub fn build(d: &mut LeafData) -> Self {
        d.pars
            .register_string("filename", "default.txt", "Name of the file containing the input data");
        let columns = (1..=Self::NUMBER_OF_COLUMNS)
            .map(|i| d.output(&format!("column_{i}"), 0.0, "Output value read from column in file"))
            .collect();
        Self {
            columns,
            table: Vec::new(),
        }
    }

    /// Replaces the table with the rows of `contents`, sorted by time (Swift `loadFromText`).
    pub fn load_from_text(&mut self, contents: &str) {
        let mut by_time: BTreeMap<i64, (f64, Vec<f64>)> = BTreeMap::new();
        for line in contents.split(is_newline) {
            let mut tokens = line.split(char::is_whitespace).filter(|s| !s.is_empty());
            let Some(t) = tokens.next().and_then(finite) else {
                continue;
            };
            let mut row = Vec::new();
            for token in tokens.take(Self::NUMBER_OF_COLUMNS) {
                match finite(token) {
                    Some(v) => row.push(v),
                    None => break,
                }
            }
            // Swift `byTime[t] = rowValues`: the value is replaced, the key first inserted stays.
            by_time
                .entry(key(t))
                .and_modify(|e| e.1 = row.clone())
                .or_insert((t, row));
        }
        self.table = by_time.into_values().collect();
    }

    /// The loaded rows, `(time, values)` in time order.
    pub fn table(&self) -> &[(f64, Vec<f64>)] {
        &self.table
    }

    fn set_all(&self, d: &mut LeafData, value_of: impl Fn(usize) -> f64) {
        for (i, &c) in self.columns.iter().enumerate() {
            let _ = d.outputs.set(c, value_of(i)); // Swift `try? outputs.setScalar`
        }
    }
}

impl Dynamics for ReadTextInput {
    fn type_name(&self) -> &str {
        "ReadTextInput"
    }

    /// Zeroes the outputs, then loads `filename` unless it is empty or `default.txt`; an unreadable file (missing,
    /// not UTF-8) leaves the table unchanged (Swift `try? String(contentsOfFile:)`).
    fn pre_sim(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        self.set_all(d, |_| 0.0);
        // Swift `pars.filename`, by name.
        let path = d.pars.get_string("filename").map(str::to_string).unwrap_or_default();
        if path.is_empty() || path == "default.txt" {
            return Ok(());
        }
        if let Ok(contents) = std::fs::read_to_string(&path) {
            self.load_from_text(&contents);
        }
        Ok(())
    }

    /// The last row with `time <= t + 1e-12` (the first row before it); zeros without a table.
    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        if self.table.is_empty() {
            self.set_all(d, |_| 0.0);
            return Ok(());
        }
        let (mut lo, mut hi, mut chosen) = (0i64, self.table.len() as i64 - 1, 0usize);
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let row_time = self.table.get(mid as usize).map_or(f64::NAN, |r| r.0);
            if row_time <= time + 1e-12 {
                chosen = mid as usize;
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let values = self.table.get(chosen).map(|r| r.1.as_slice()).unwrap_or_default();
        self.set_all(d, |i| values.get(i).copied().unwrap_or(0.0));
        Ok(())
    }
}
