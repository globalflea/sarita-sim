// Copyright (c) 2026 the Sarita project authors

//! Test-only emitter for the boundary-loop trace (port of Swift `HybridBoundaryLoopTraceEmitter`): writes the
//! bridge's [`HybridLoopTraceRecord`]s as a TLA+ data module `HybridBoundaryLoopTraceData_<name>.tla` in exactly the
//! Swift emitter's format, and reads the records of a module back as field lists for a field-by-field comparison.

#![allow(dead_code)]

use crate::hybrid_support::generator;
use crate::trace_files::{traces, write_or_compare};
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::trace::HybridLoopTraceRecord;
use sarita_sim::hybrid::{
    HybridError, HybridHandler, HybridRunRequest, HybridRunSummary, HybridSimulation,
};

pub type Records = Vec<HybridLoopTraceRecord>;

pub fn module_name(name: &str) -> String {
    format!("HybridBoundaryLoopTraceData_{name}")
}

/// The module's text; `note` is its one-line comment. Panics on an `Unsupported` record (never emitted).
pub fn module(name: &str, note: &str, records: &[HybridLoopTraceRecord]) -> String {
    let body = records.iter().map(line).collect::<Vec<_>>().join(",\n    ");
    format!(
        "---- MODULE {} ----\n\\* {note}\nEXTENDS HybridBoundaryLoopTrace\n\nTraceLogValue == <<\n    {body}\n>>\n====\n",
        module_name(name)
    )
}

fn op(s: &str) -> String {
    format!("\"{s}\"")
}

fn boolean(b: bool) -> String {
    if b { "TRUE" } else { "FALSE" }.to_owned()
}

fn list(values: &[i64]) -> String {
    let parts: Vec<String> = values.iter().map(i64::to_string).collect();
    format!("<<{}>>", parts.join(", "))
}

/// The record's fields in the fixtures' order: op end grid zeno events disc t sched k next keyframe stop crossing
/// observer samples done err.
pub fn fields(record: &HybridLoopTraceRecord) -> Vec<(&'static str, String)> {
    use HybridLoopTraceRecord as R;
    match record {
        R::Init {
            end,
            grid,
            zeno,
            events,
            disc,
        } => vec![
            ("op", op("init")),
            ("end", end.to_string()),
            ("grid", grid.to_string()),
            ("zeno", zeno.to_string()),
            ("events", list(events)),
            ("disc", disc.to_string()),
        ],
        R::Resume => vec![("op", op("resume"))],
        R::Dispatch { t, sched, stop } => vec![
            ("op", op("dispatch")),
            ("t", t.to_string()),
            ("sched", list(sched)),
            ("stop", boolean(*stop)),
        ],
        R::Discrete { disc, sched, stop } => vec![
            ("op", op("discrete")),
            ("disc", disc.to_string()),
            ("sched", list(sched)),
            ("stop", boolean(*stop)),
        ],
        R::Sample { k, stop, done } => vec![
            ("op", op("sample")),
            ("k", k.to_string()),
            ("stop", boolean(*stop)),
            ("done", boolean(*done)),
        ],
        R::Plan { next, keyframe } => vec![
            ("op", op("plan")),
            ("next", next.to_string()),
            ("keyframe", boolean(*keyframe)),
        ],
        R::Integrate {
            stop,
            crossing,
            observer,
            samples,
        } => vec![
            ("op", op("integrate")),
            ("stop", stop.to_string()),
            ("crossing", boolean(*crossing)),
            ("observer", boolean(*observer)),
            ("samples", list(samples)),
        ],
        R::Fail(err) => vec![("op", op("fail")), ("err", op(err.name()))],
        R::Unsupported(reason) => panic!("unsupported records are never emitted ({reason})"),
    }
}

/// One record.
pub fn line(record: &HybridLoopTraceRecord) -> String {
    let parts: Vec<String> = fields(record)
        .into_iter()
        .map(|(k, v)| format!("{k} |-> {v}"))
        .collect();
    format!("[{}]", parts.join(", "))
}

/// The record lines of a module.
pub fn record_lines(module_text: &str) -> Vec<String> {
    module_text
        .lines()
        .skip_while(|l| !l.starts_with("TraceLogValue == <<"))
        .skip(1)
        .take_while(|l| *l != ">>")
        .map(|l| l.trim().trim_end_matches(',').to_owned())
        .collect()
}

/// Parses one record line `[a |-> x, b |-> <<1, 2>>]` into its fields, in order (values as written).
pub fn parse_line(text: &str) -> Vec<(String, String)> {
    let inner = text.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i <= bytes.len() {
        let at_end = i == bytes.len();
        if !at_end && bytes[i] == b'<' && bytes.get(i + 1) == Some(&b'<') {
            depth += 1;
            i += 2;
            continue;
        }
        if !at_end && bytes[i] == b'>' && bytes.get(i + 1) == Some(&b'>') {
            depth -= 1;
            i += 2;
            continue;
        }
        if at_end || (bytes[i] == b',' && depth == 0) {
            let part = inner[start..i].trim();
            let (key, value) = part.split_once("|->").expect("a field");
            out.push((key.trim().to_owned(), value.trim().to_owned()));
            start = i + 1;
        }
        i += 1;
    }
    out
}

/// What a trace covers (Swift `HybridRecordedTraceTests.Coverage`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub dispatches: usize,
    pub discretes: usize,
    pub crossings: usize,
    pub keyframe_plans: usize,
    pub resumes: usize,
    pub observer_stops: usize,
    pub fails: Vec<&'static str>,
}

impl Coverage {
    pub fn of(records: &[HybridLoopTraceRecord]) -> Self {
        use HybridLoopTraceRecord as R;
        let mut c = Self::default();
        for record in records {
            match record {
                R::Dispatch { .. } => c.dispatches += 1,
                R::Discrete { .. } => c.discretes += 1,
                R::Integrate {
                    crossing, observer, ..
                } => {
                    c.crossings += usize::from(*crossing);
                    c.observer_stops += usize::from(*observer);
                }
                R::Plan { keyframe, .. } => c.keyframe_plans += usize::from(*keyframe),
                R::Resume => c.resumes += 1,
                R::Fail(err) => c.fails.push(err.name()),
                _ => {}
            }
        }
        c
    }
}

pub fn unsupported(records: &Records) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| match r {
            HybridLoopTraceRecord::Unsupported(reason) => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

/// Writes (or checks) `rs_<name>` and checks its records against Swift's module `swift` field for field.
pub fn emit(name: &str, note: &str, records: &Records, swift: &str) -> Coverage {
    assert!(
        unsupported(records).is_empty(),
        "{:?}",
        unsupported(records)
    );
    let full = format!("rs_{name}");
    let text = module(&full, note, records);
    write_or_compare(&format!("{}.tla", module_name(&full)), &text);
    let swift_text =
        std::fs::read_to_string(traces().join(format!("swift/{}.tla", module_name(swift))))
            .expect("Swift module");
    let theirs: Vec<Vec<(String, String)>> = record_lines(&swift_text)
        .iter()
        .map(|l| parse_line(l))
        .collect();
    let ours: Vec<Vec<(String, String)>> = records
        .iter()
        .map(|r| {
            fields(r)
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect()
        })
        .collect();
    assert_eq!(
        ours.len(),
        theirs.len(),
        "{name}: record count vs Swift {swift}"
    );
    for (i, (a, b)) in ours.iter().zip(&theirs).enumerate() {
        assert_eq!(a, b, "{name}: record {} differs from Swift {swift}", i + 1);
    }
    Coverage::of(records)
}

/// Runs `req` to completion in one call.
pub fn finished(
    hybrid: &mut HybridSimulation,
    req: &HybridRunRequest,
    h: &mut impl HybridHandler<DynError>,
) -> Result<HybridRunSummary, HybridError<DynError>> {
    Ok(*hybrid
        .run(req, &mut generator(), h, None)?
        .finished()
        .expect("finished"))
}
