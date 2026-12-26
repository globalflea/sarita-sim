// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! Pre-simulation parameters: strings, vectors, matrices, scalar
//! maps and vector maps, by name, in registration order. Swift's dictionaries are only read by key and compared,
//! so ordered maps change no result. A registration always bumps the revision; a write bumps
//! it when the value differs under `!=`, element-wise for vectors, matrices and maps (NaN differs).

use std::collections::BTreeMap;
use std::fmt;

use crate::error::DynError;

/// Scalar map parameter (`std::map<std::string, double>`).
pub type ParMap = BTreeMap<String, f64>;
/// Vector map parameter (`std::map<std::string, std::vector<double>>`).
pub type ParVectorMap = BTreeMap<String, Vec<f64>>;

/// Kind of a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParKind {
    /// `String`.
    String,
    /// `Vec<f64>`.
    Vector,
    /// Rows of `f64`, any shape (Swift `[[Double]]`, not checked to be rectangular).
    Matrix,
    /// [`ParMap`].
    Map,
    /// [`ParVectorMap`].
    VectorMap,
}

impl ParKind {
    /// Swift's type name in mismatch messages (`"Parameter 'p' is not a vector map"`).
    fn swift_name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Vector => "vector",
            Self::Matrix => "matrix",
            Self::Map => "map",
            Self::VectorMap => "vector map",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ParValue {
    String(String),
    Vector(Vec<f64>),
    Matrix(Vec<Vec<f64>>),
    Map(ParMap),
    VectorMap(ParVectorMap),
}

impl ParValue {
    fn kind(&self) -> ParKind {
        match self {
            Self::String(_) => ParKind::String,
            Self::Vector(_) => ParKind::Vector,
            Self::Matrix(_) => ParKind::Matrix,
            Self::Map(_) => ParKind::Map,
            Self::VectorMap(_) => ParKind::VectorMap,
        }
    }
}

/// A system's parameters (Swift `pars`).
#[derive(Clone, Debug, Default)]
pub struct ParameterSet {
    values: BTreeMap<String, ParValue>,
    descriptions: BTreeMap<String, String>,
    order: Vec<String>,
    revision: u64,
}

macro_rules! typed_access {
    ($get:ident, $set:ident, $variant:ident, $kind:ident, $ref:ty, $own:ty, $conv:expr) => {
        #[doc = concat!("Reads a ", stringify!($kind), " parameter (Swift `", stringify!($get), "`).")]
        pub fn $get(&self, name: &str) -> Result<$ref, DynError> {
            match self.lookup(name, ParKind::$kind)? {
                ParValue::$variant(v) => Ok(v),
                _ => Err(self.mismatch(name, ParKind::$kind)),
            }
        }

        #[doc = concat!("Writes a ", stringify!($kind), " parameter (Swift `", stringify!($set), "`).")]
        pub fn $set(&mut self, name: &str, value: $own) -> Result<(), DynError> {
            self.lookup(name, ParKind::$kind)?;
            self.write(name, ParValue::$variant($conv(value)));
            Ok(())
        }
    };
}

impl ParameterSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&mut self, name: &str, value: ParValue, description: &str) {
        self.revision = self.revision.wrapping_add(1);
        if !self.order.iter().any(|n| n == name) {
            self.order.push(name.to_string());
        }
        self.values.insert(name.to_string(), value);
        self.descriptions.insert(name.to_string(), description.to_string());
    }

    /// Registers a string parameter (Swift `registerString`).
    pub fn register_string(&mut self, name: &str, initial: &str, description: &str) {
        self.register(name, ParValue::String(initial.to_string()), description);
    }

    /// Registers a vector parameter (Swift `registerVector`).
    pub fn register_vector(&mut self, name: &str, initial: &[f64], description: &str) {
        self.register(name, ParValue::Vector(initial.to_vec()), description);
    }

    /// Registers a matrix parameter (Swift `registerMatrix`).
    pub fn register_matrix(&mut self, name: &str, initial: &[Vec<f64>], description: &str) {
        self.register(name, ParValue::Matrix(initial.to_vec()), description);
    }

    /// Registers a scalar map parameter (Swift `registerMap`).
    pub fn register_map(&mut self, name: &str, initial: ParMap, description: &str) {
        self.register(name, ParValue::Map(initial), description);
    }

    /// Registers a vector map parameter (Swift `registerVectorMap`).
    pub fn register_vector_map(&mut self, name: &str, initial: ParVectorMap, description: &str) {
        self.register(name, ParValue::VectorMap(initial), description);
    }

    fn mismatch(&self, name: &str, want: ParKind) -> DynError {
        if self.contains(name) {
            DynError::TypeMismatch(format!("Parameter '{name}' is not a {}", want.swift_name()))
        } else {
            DynError::UnknownParameter(name.to_string())
        }
    }

    fn lookup(&self, name: &str, want: ParKind) -> Result<&ParValue, DynError> {
        match self.values.get(name) {
            Some(v) if v.kind() == want => Ok(v),
            _ => Err(self.mismatch(name, want)),
        }
    }

    fn write(&mut self, name: &str, value: ParValue) {
        if let Some(old) = self.values.get_mut(name) {
            if *old != value {
                self.revision = self.revision.wrapping_add(1);
            }
            *old = value;
        }
    }

    typed_access!(get_string, set_string, String, String, &str, &str, str::to_string);
    typed_access!(get_vector, set_vector, Vector, Vector, &[f64], &[f64], <[f64]>::to_vec);
    typed_access!(
        get_matrix,
        set_matrix,
        Matrix,
        Matrix,
        &[Vec<f64>],
        &[Vec<f64>],
        <[Vec<f64>]>::to_vec
    );
    typed_access!(get_map, set_map, Map, Map, &ParMap, ParMap, std::convert::identity);
    typed_access!(
        get_vector_map,
        set_vector_map,
        VectorMap,
        VectorMap,
        &ParVectorMap,
        ParVectorMap,
        std::convert::identity
    );

    /// Whether `name` is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// Kind of `name`.
    pub fn kind(&self, name: &str) -> Option<ParKind> {
        self.values.get(name).map(ParValue::kind)
    }

    /// Names in registration order (Swift `allNames`).
    pub fn all_names(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(String::as_str)
    }

    /// Description of `name` (Swift `getDescription`).
    pub fn description(&self, name: &str) -> Result<&str, DynError> {
        self.descriptions
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| DynError::UnknownParameter(name.to_string()))
    }

    /// Every name with its description (Swift `descriptionMap`).
    pub fn description_map(&self) -> &BTreeMap<String, String> {
        &self.descriptions
    }

    /// Counter that grows whenever a registration or a write changes a value.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

impl fmt::Display for ParameterSet {
    /// `name: description` per parameter in registration order (Swift `description`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<String> = self
            .order
            .iter()
            .map(|n| format!("{n}: {}", self.descriptions.get(n).map_or("", String::as_str)))
            .collect();
        f.write_str(&lines.join("\n"))
    }
}
