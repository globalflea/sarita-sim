// Copyright (c) 2026 the Sarita project authors

//! Test-only recorder and emitter for the scrub trace (port of Swift `HybridScrubTraceRecorder` and
//! `HybridScrubTraceEmitter`): turns the bridge's [`HybridScrubTraceRecord`]s into lines in
//! `gen_scrub_fixtures.py`'s field order (op p kind tgt t lkf res m f end kf), adds the user's pauses, resolves
//! every successful scrub's `m` and `f` against a fresh run to its target, and writes the TLA+ data module.

#![allow(dead_code)]

pub mod ball;
pub mod host;

use sarita_sim::hybrid::trace::{HybridScrubReplayState, HybridScrubTraceRecord};

/// One line of a `HybridScrubTrace` log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub op: String,
    pub p: Option<String>,
    pub kind: Option<String>,
    pub tgt: Option<i64>,
    pub t: Option<i64>,
    pub lkf: Option<i64>,
    pub res: Option<String>,
    pub m: Option<bool>,
    pub f: Option<bool>,
    pub end: Option<i64>,
    pub kf: Option<i64>,
}

fn quoted(s: &str) -> String {
    format!("\"{s}\"")
}

fn boolean(b: bool) -> String {
    if b { "TRUE" } else { "FALSE" }.to_owned()
}

impl Line {
    pub fn op(op: &str) -> Self {
        Self {
            op: op.to_owned(),
            ..Self::default()
        }
    }

    /// The fields in order, as written.
    pub fn fields(&self) -> Vec<(String, String)> {
        let mut out = vec![("op".to_owned(), quoted(&self.op))];
        let mut push = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                out.push((k.to_owned(), v));
            }
        };
        push("p", self.p.as_deref().map(quoted));
        push("kind", self.kind.as_deref().map(quoted));
        push("tgt", self.tgt.map(|v| v.to_string()));
        push("t", self.t.map(|v| v.to_string()));
        push("lkf", self.lkf.map(|v| v.to_string()));
        push("res", self.res.as_deref().map(quoted));
        push("m", self.m.map(boolean));
        push("f", self.f.map(boolean));
        push("end", self.end.map(|v| v.to_string()));
        push("kf", self.kf.map(|v| v.to_string()));
        out
    }

    pub fn text(&self) -> String {
        let parts: Vec<String> = self
            .fields()
            .into_iter()
            .map(|(k, v)| format!("{k} |-> {v}"))
            .collect();
        format!("[{}]", parts.join(", "))
    }
}

/// A successful scrub's `ret` line, its target and the state it left.
pub struct Replay {
    pub line: usize,
    pub target: i64,
    pub state: HybridScrubReplayState,
    pub model_matches: bool,
    pub fel_matches: bool,
}

/// Collects the lines (Swift `HybridScrubTraceRecorder`).
#[derive(Default)]
pub struct Recorder {
    pub lines: Vec<Line>,
    pub unsupported: Vec<String>,
    pub replays: Vec<Replay>,
    targets: std::collections::BTreeMap<String, i64>,
}

impl Recorder {
    /// Takes the bridge's records.
    pub fn add(&mut self, records: Vec<HybridScrubTraceRecord>) {
        use HybridScrubTraceRecord as R;
        for record in records {
            match record {
                R::Call {
                    caller,
                    kind,
                    target,
                } => {
                    self.targets.insert(caller.clone(), target);
                    let line = Line {
                        p: Some(caller),
                        kind: Some(kind.name().into()),
                        tgt: Some(target),
                        ..Line::op("call")
                    };
                    self.lines.push(line);
                }
                R::Restore { caller, t } => self.lines.push(Line {
                    p: Some(caller),
                    t: Some(t),
                    ..Line::op("restore")
                }),
                R::Keyframe { caller, t, lkf } => {
                    self.lines.push(Line {
                        p: Some(caller),
                        t: Some(t),
                        lkf: Some(lkf),
                        ..Line::op("keyframe")
                    });
                }
                R::Ret {
                    caller,
                    result,
                    replay,
                } => {
                    if let (Some(state), Some(&target)) = (replay, self.targets.get(&caller)) {
                        self.replays.push(Replay {
                            line: self.lines.len(),
                            target,
                            state: *state,
                            model_matches: false,
                            fel_matches: false,
                        });
                    }
                    let line = Line {
                        p: Some(caller),
                        res: Some(result.into()),
                        m: Some(false),
                        f: Some(false),
                        ..Line::op("ret")
                    };
                    self.lines.push(line);
                }
                R::Unsupported(reason) => self.unsupported.push(reason),
            }
        }
    }

    /// The user paused the clock (between calls).
    pub fn pause(&mut self) {
        self.lines.push(Line::op("pause"));
    }

    /// The user resumed the clock (between calls).
    pub fn unpause(&mut self) {
        self.lines.push(Line::op("unpause"));
    }

    /// Sets `m` and `f` of every successful scrub's `ret` against `reference(target)`, a fresh run to the target:
    /// model, generator and choice index (`m`); pending events by time, priority, tag and description (`f`).
    pub fn resolve(&mut self, mut reference: impl FnMut(i64) -> HybridScrubReplayState) {
        for replay in &mut self.replays {
            let expected = reference(replay.target);
            let s = &replay.state;
            replay.model_matches = s.model == expected.model
                && s.generator == expected.generator
                && s.choice_index == expected.choice_index;
            let keys = |st: &HybridScrubReplayState| -> Vec<_> {
                st.pending
                    .iter()
                    .map(|e| (e.time, e.priority, e.payload.clone()))
                    .collect()
            };
            replay.fel_matches = keys(s) == keys(&expected);
            self.lines[replay.line].m = Some(replay.model_matches);
            self.lines[replay.line].f = Some(replay.fel_matches);
        }
    }
}

pub fn module_name(name: &str) -> String {
    format!("HybridScrubTraceData_{name}")
}

/// The module: an `init` line with the runs' `until` (`end`) and the keyframe interval (`kf`), then `lines`.
pub fn module(name: &str, note: &str, end: i64, kf: i64, lines: &[Line]) -> String {
    let init = Line {
        end: Some(end),
        kf: Some(kf),
        ..Line::op("init")
    };
    let body: Vec<String> = std::iter::once(&init)
        .chain(lines)
        .map(Line::text)
        .collect();
    format!(
        "---- MODULE {} ----\n\\* {note}\nEXTENDS HybridScrubTrace\n\nTraceLogValue == <<\n    {}\n>>\n====\n",
        module_name(name),
        body.join(",\n    ")
    )
}
