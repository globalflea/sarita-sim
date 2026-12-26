// Copyright (c) 2026 the Sarita project authors

//! Test-only trace recording for `FutureEventList` (port of the Swift `TracingFutureEventList` and
//! `FutureEventListTraceEmitter`): records each call in the record format of `FutureEventListTrace.tla` (its header
//! comment) and writes TLA+ data modules in exactly the Swift emitter's format.

pub mod driver;

use sarita_sim::{
    EventId, FutureEventList, FutureEventListSnapshot, Scheduled, SimEvent, VirtualTime,
};
use std::collections::BTreeMap;

/// One recorded call: `id` is the recorder's number for the event (1, 2, 3, … in scheduling order; 0 for an id
/// never scheduled here, or nil for peek/pop), `count` is `len()` right after the call, `t` is in microseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Schedule {
        t: u64,
        p: i32,
        id: u64,
        seq: u64,
        count: usize,
    },
    Cancel {
        id: u64,
        res: bool,
        count: usize,
    },
    Peek {
        id: u64,
        count: usize,
    },
    Pop {
        id: u64,
        count: usize,
    },
    Snapshot {
        count: usize,
    },
    Restore {
        count: usize,
    },
}

/// A call the trace spec cannot express.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    /// A time that is not a whole microsecond (the spec's times are Swift's microseconds).
    NotWholeMicros(VirtualTime),
    /// A restore from a snapshot other than the most recent one taken through the recorder.
    RestoreNotFromLatestSnapshot,
}

/// Wraps a real list, forwards every call unchanged and records it.
#[derive(Debug, Default)]
pub struct TracingFel {
    pub base: FutureEventList<SimEvent>,
    pub records: Vec<Record>,
    numbers: BTreeMap<EventId, u64>,
    latest: Option<FutureEventListSnapshot<SimEvent>>,
}

impl TracingFel {
    pub fn number(&self, id: EventId) -> u64 {
        self.numbers.get(&id).copied().unwrap_or(0)
    }

    fn number_of(&self, event: Option<&Scheduled<SimEvent>>) -> u64 {
        event.map_or(0, |event| self.number(event.id))
    }

    pub fn schedule(
        &mut self,
        time: VirtualTime,
        priority: i32,
        tag: &str,
    ) -> Result<EventId, TraceError> {
        if !time.is_whole_micros() {
            return Err(TraceError::NotWholeMicros(time));
        }
        let id = self.base.schedule(time, priority, SimEvent::tagged(tag));
        let number = self.numbers.len() as u64 + 1;
        // The spec numbers ids 1, 2, 3, … in scheduling order; a fresh list's ids are exactly that.
        assert_eq!(id.get(), number, "event ids follow scheduling order");
        self.numbers.insert(id, number);
        let seq = self.base.get(id).map_or(0, |event| event.sequence);
        self.records.push(Record::Schedule {
            t: time.as_micros(),
            p: priority,
            id: number,
            seq,
            count: self.base.len(),
        });
        Ok(id)
    }

    pub fn cancel(&mut self, id: EventId) -> bool {
        let res = self.base.cancel(id);
        self.records.push(Record::Cancel {
            id: self.number(id),
            res,
            count: self.base.len(),
        });
        res
    }

    pub fn peek(&mut self) -> Option<Scheduled<SimEvent>> {
        let event = self.base.peek().cloned();
        self.records.push(Record::Peek {
            id: self.number_of(event.as_ref()),
            count: self.base.len(),
        });
        event
    }

    pub fn pop(&mut self) -> Option<Scheduled<SimEvent>> {
        let event = self.base.pop();
        self.records.push(Record::Pop {
            id: self.number_of(event.as_ref()),
            count: self.base.len(),
        });
        event
    }

    pub fn snapshot(&mut self) -> FutureEventListSnapshot<SimEvent> {
        let snapshot = self.base.snapshot();
        self.latest = Some(snapshot.clone());
        self.records.push(Record::Snapshot {
            count: self.base.len(),
        });
        snapshot
    }

    /// Only the most recent snapshot: the trace spec keeps one.
    pub fn restore(
        &mut self,
        snapshot: &FutureEventListSnapshot<SimEvent>,
    ) -> Result<(), TraceError> {
        if self.latest.as_ref() != Some(snapshot) {
            return Err(TraceError::RestoreNotFromLatestSnapshot);
        }
        self.base
            .restore(snapshot)
            .expect("a snapshot of this list");
        self.records.push(Record::Restore {
            count: self.base.len(),
        });
        Ok(())
    }
}

pub fn module_name(name: &str) -> String {
    format!("FutureEventListTraceData_{name}")
}

/// The module's text; `note` is its one-line comment.
pub fn module(name: &str, note: &str, records: &[Record]) -> String {
    let body = records.iter().map(line).collect::<Vec<_>>().join(",\n    ");
    format!(
        "---- MODULE {} ----\n\\* {note}\nEXTENDS FutureEventListTrace\n\nTraceLogValue == <<\n    {body}\n>>\n====\n",
        module_name(name)
    )
}

/// One record, fields in the fixtures' order: op, t, p, id, seq, res, count.
pub fn line(record: &Record) -> String {
    let fields: Vec<(&str, String)> = match record {
        Record::Schedule {
            t,
            p,
            id,
            seq,
            count,
        } => vec![
            ("op", "\"schedule\"".into()),
            ("t", t.to_string()),
            ("p", p.to_string()),
            ("id", id.to_string()),
            ("seq", seq.to_string()),
            ("count", count.to_string()),
        ],
        Record::Cancel { id, res, count } => vec![
            ("op", "\"cancel\"".into()),
            ("id", id.to_string()),
            ("res", if *res { "TRUE" } else { "FALSE" }.into()),
            ("count", count.to_string()),
        ],
        Record::Peek { id, count } => vec![
            ("op", "\"peek\"".into()),
            ("id", id.to_string()),
            ("count", count.to_string()),
        ],
        Record::Pop { id, count } => vec![
            ("op", "\"pop\"".into()),
            ("id", id.to_string()),
            ("count", count.to_string()),
        ],
        Record::Snapshot { count } => {
            vec![("op", "\"snapshot\"".into()), ("count", count.to_string())]
        }
        Record::Restore { count } => {
            vec![("op", "\"restore\"".into()), ("count", count.to_string())]
        }
    };
    let inner: Vec<String> = fields.iter().map(|(k, v)| format!("{k} |-> {v}")).collect();
    format!("[{}]", inner.join(", "))
}

/// The record lines of a module (between `TraceLogValue == <<` and `>>`), without the trailing commas.
pub fn record_lines(module_text: &str) -> Vec<String> {
    module_text
        .lines()
        .skip_while(|l| !l.starts_with("TraceLogValue == <<"))
        .skip(1)
        .take_while(|l| *l != ">>")
        .map(|l| l.trim().trim_end_matches(',').to_owned())
        .collect()
}
