// Copyright (c) 2026 the Sarita project authors

//! Shared by the trace tests: where the modules live, regeneration (`SARITA_SIM_WRITE_TRACES=1`) or comparison
//! with the committed files, and each test's own section of `expected_rs.txt`.

#![allow(dead_code)]

use std::path::PathBuf;

pub const EXPECTED: &str = "expected_rs.txt";
pub const HEADER: &str = "# trace data module                          expected";

pub fn traces() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/traces")
}

pub fn writing() -> bool {
    std::env::var("SARITA_SIM_WRITE_TRACES").as_deref() == Ok("1")
}

/// Writes `text` (when regenerating) or compares it with the committed file.
pub fn write_or_compare(file: &str, text: &str) {
    let path = traces().join(file);
    if writing() {
        std::fs::write(&path, text).expect("write trace");
    } else {
        let committed = std::fs::read_to_string(&path).expect("committed trace");
        assert_eq!(text, committed, "{file} is stale: regenerate it");
    }
}

/// One row of `expected_rs.txt`.
pub fn row(module: &str, expected: &str) -> String {
    format!("{module:<44}{expected}")
}

/// The rows of `expected_rs.txt` whose module starts with `prefix` are exactly `rows`, in order. Regenerating
/// replaces them in place (or appends them) and keeps every other line.
pub fn expected_section(prefix: &str, rows: &[String]) {
    let path = traces().join(EXPECTED);
    let current = std::fs::read_to_string(&path).unwrap_or_else(|_| format!("{HEADER}\n"));
    let ours = |line: &&str| line.starts_with(prefix);
    if writing() {
        let mut lines: Vec<String> = Vec::new();
        let mut placed = false;
        for line in current.lines() {
            if ours(&line) {
                if !placed {
                    lines.extend(rows.iter().cloned());
                    placed = true;
                }
            } else {
                lines.push(line.to_owned());
            }
        }
        if !placed {
            lines.extend(rows.iter().cloned());
        }
        std::fs::write(&path, lines.join("\n") + "\n").expect("write expected outcomes");
    } else {
        let committed: Vec<&str> = current.lines().filter(ours).collect();
        assert_eq!(
            committed, rows,
            "{EXPECTED} is stale for {prefix}*: regenerate it"
        );
        assert!(current.starts_with(HEADER));
    }
}
