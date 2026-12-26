// Copyright (c) 2026 the Sarita project authors

//! Timing and output: wall-clock measurement of a benchmark body (the binary measures the engine; model time
//! never comes from here) and the JSON object every command prints with `--json`.

use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// Runs `body` and returns its result with the wall time it took.
pub fn time<T>(body: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = body();
    (value, start.elapsed())
}

/// Nanoseconds of `d`, saturating.
pub fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// `d / n` for a per-item figure (`n` of 0 counts as 1).
pub fn per(d: Duration, n: u64) -> Duration {
    Duration::from_nanos(nanos(d) / n.max(1))
}

/// A benchmark's result: workload parameters, deterministic counts, wall times (ns), each an ordered map.
#[derive(Debug, Default)]
pub struct Report {
    pub workload: Map<String, Value>,
    pub counts: Map<String, Value>,
    pub wall_ns: Map<String, Value>,
}

impl Report {
    /// Records a workload parameter.
    pub fn workload(&mut self, key: &str, value: impl Into<Value>) {
        self.workload.insert(key.to_owned(), value.into());
    }

    /// Records a deterministic count.
    pub fn count(&mut self, key: &str, value: impl Into<Value>) {
        self.counts.insert(key.to_owned(), value.into());
    }

    /// Records a wall time.
    pub fn wall(&mut self, key: &str, d: Duration) {
        self.wall_ns.insert(key.to_owned(), Value::from(nanos(d)));
    }

    /// Prints the one JSON object of `command`.
    pub fn print_json(self, command: &str) {
        let object = json!({
            "command": command,
            "workload": Value::Object(self.workload),
            "counts": Value::Object(self.counts),
            "wall_ns": Value::Object(self.wall_ns),
        });
        println!("{object}");
    }
}

/// Prints `line` unless the output is JSON.
pub fn say(json: bool, line: impl AsRef<str>) {
    if !json {
        println!("{}", line.as_ref());
    }
}
