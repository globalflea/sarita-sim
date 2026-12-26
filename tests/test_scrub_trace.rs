// Copyright (c) 2026 the Sarita project authors

//! Trace validation of `TimelineScrubber` against `TimelineScrubTrace.tla` of the Swift
//! reference: recorded Rust sessions written as TLA+ data modules in `tests/traces/`, which are
//! checked with TLC (`expected_rs.txt` lists the expected outcomes; `check-traces.sh` picks the spec from the module
//! name). These tests generate the modules and keep the committed copies honest. Regenerate after a change:
//! `SARITA_SIM_WRITE_TRACES=1 cargo test --test test_scrub_trace`
//!
//! `tests/traces/swift/` holds verbatim copies of the hand-made Swift fixtures `TimelineScrubTraceData_nominal`,
//! `_no_keyframe`, `_paused_scrub` and `_tamper_skip_event` (frozen reference of
//! 2026-11-16): the Rust sessions re-record the first three, and the tampered copy, record for record.

mod scrub_support;
mod scrub_trace;
mod trace_files;

use scrub_trace::{Record, Scenario, Session, TraceError, module, module_name, record_lines};
use trace_files::{expected_section, row, traces, write_or_compare};

const TICKS: [u64; 3] = [100, 300, 500];
const ARRIVALS: [u64; 8] = [100, 200, 300, 400, 500, 600, 700, 800];

fn nominal() -> Vec<Record> {
    let mut s = Session::start(Scenario::Ticks(TICKS.to_vec()), 1, 600, &[0, 200, 400]).unwrap();
    for tgt in [300, 500, 100, 250] {
        s.scrub(tgt);
    }
    s.finish().unwrap()
}

fn no_keyframe() -> Vec<Record> {
    let mut s = Session::start(Scenario::Ticks(TICKS.to_vec()), 1, 600, &[200, 400]).unwrap();
    s.scrub(100);
    s.scrub(300);
    s.finish().unwrap()
}

fn paused_scrub() -> Vec<Record> {
    let mut s = Session::start(Scenario::Ticks(TICKS.to_vec()), 1, 600, &[0, 200, 400]).unwrap();
    s.pause();
    s.scrub(300);
    s.unpause();
    s.finish().unwrap()
}

/// Generator-drawing handlers; scrubs back and forward, onto a keyframe, and between events.
fn draws() -> Vec<Record> {
    let mut s = Session::start(
        Scenario::Arrivals(ARRIVALS.to_vec()),
        7,
        900,
        &[0, 255, 455, 655],
    )
    .unwrap();
    for tgt in [700, 300, 900, 120, 455, 600, 270] {
        s.scrub(tgt);
    }
    s.finish().unwrap()
}

/// Pauses and resumes between scrubs of the drawing model.
fn draws_paused() -> Vec<Record> {
    let mut s = Session::start(
        Scenario::Arrivals(ARRIVALS.to_vec()),
        11,
        900,
        &[0, 355, 705],
    )
    .unwrap();
    s.pause();
    s.scrub(500);
    s.scrub(200);
    s.unpause();
    s.scrub(850);
    s.pause();
    s.scrub(50);
    let model = s.model();
    assert!(model.clock.is_paused());
    s.finish().unwrap()
}

/// No keyframe before the first scrub's target; then scrubs from keyframes not at 0.
fn draws_no_kf() -> Vec<Record> {
    let mut s = Session::start(Scenario::Arrivals(ARRIVALS.to_vec()), 3, 900, &[305, 605]).unwrap();
    for tgt in [150, 650, 350, 900, 304] {
        s.scrub(tgt);
    }
    s.finish().unwrap()
}

struct Case {
    name: &'static str,
    note: &'static str,
    records: fn() -> Vec<Record>,
}

const HAND_MADE_NOTE: &str =
    "Re-recorded by Sarita Sim test_scrub_trace from the hand-made Swift fixture.";

const RECORDED: [Case; 6] = [
    Case {
        name: "rs_nominal",
        note: HAND_MADE_NOTE,
        records: nominal,
    },
    Case {
        name: "rs_no_keyframe",
        note: HAND_MADE_NOTE,
        records: no_keyframe,
    },
    Case {
        name: "rs_paused_scrub",
        note: HAND_MADE_NOTE,
        records: paused_scrub,
    },
    Case {
        name: "rs_draws",
        note: "Recorded: a queueing model whose handlers draw; scrubs back, forward, onto a keyframe, between events.",
        records: draws,
    },
    Case {
        name: "rs_draws_paused",
        note: "Recorded: the drawing model, scrubbed while paused, resumed, paused again.",
        records: draws_paused,
    },
    Case {
        name: "rs_draws_no_kf",
        note: "Recorded: the drawing model, a target before every keyframe, then scrubs from later keyframes.",
        records: draws_no_kf,
    },
];

fn swift_lines(name: &str) -> Vec<String> {
    let file = traces().join(format!("swift/{}.tla", module_name(name)));
    record_lines(&std::fs::read_to_string(file).expect("Swift fixture"))
}

#[test]
fn hand_made_scenarios_re_record_the_swift_fixtures() {
    for (name, records) in [
        ("nominal", nominal()),
        ("no_keyframe", no_keyframe()),
        ("paused_scrub", paused_scrub()),
    ] {
        let text = module(&format!("rs_{name}"), HAND_MADE_NOTE, &records);
        assert_eq!(record_lines(&text), swift_lines(name), "{name}");
    }
}

#[test]
fn recorded_sessions_are_deterministic_and_match_the_committed_modules() {
    for case in &RECORDED {
        let records = (case.records)();
        assert_eq!(
            (case.records)(),
            records,
            "{}: same session, same trace",
            case.name
        );
        // Every scrub that returns ok reached the original run's state; every error is the no-keyframe one.
        for record in &records {
            if let Record::Ret { res, m, f } = record {
                match *res {
                    "ok" => assert!(*m && *f, "{}: {record:?}", case.name),
                    other => assert_eq!(other, "noPrecedingKeyframe", "{}", case.name),
                }
            }
        }
        let note = format!("{} Expected: accept.", case.note);
        let text = module(case.name, &note, &records);
        write_or_compare(&format!("{}.tla", module_name(case.name)), &text);
    }
}

#[test]
fn the_drawing_sessions_dispatch_and_restore() {
    let records = draws();
    let dispatches = records
        .iter()
        .filter(|r| matches!(r, Record::Dispatch { .. }))
        .count();
    let restores = records
        .iter()
        .filter(|r| matches!(r, Record::Restore { .. }))
        .count();
    assert!(dispatches >= 8, "{dispatches}");
    assert_eq!(restores, 7);
    let Record::Init { events, .. } = &records[0] else {
        panic!("init first")
    };
    assert!(
        events.iter().any(|t| t % 100 != 0),
        "departures were scheduled by handlers"
    );
}

#[test]
fn the_tampered_copy_drops_one_dispatch() {
    let nominal_text = module("rs_nominal", HAND_MADE_NOTE, &nominal());
    let lines = record_lines(&nominal_text);
    let removed = lines
        .iter()
        .position(|l| l.contains("\"dispatch\""))
        .unwrap();
    let mut tampered: Vec<String> = lines.clone();
    tampered.remove(removed);
    let reject = removed + 1;
    assert_eq!(reject, 4);
    assert_eq!(tampered, swift_lines("tamper_skip_event"));
    let note = format!(
        "rs_nominal with the event at 300 not handed to the handler. Expected: reject {reject}."
    );
    let text = format!(
        "---- MODULE {} ----\n\\* {note}\nEXTENDS TimelineScrubTrace\n\nTraceLogValue == <<\n    {}\n>>\n====\n",
        module_name("rs_tamper_skip_event"),
        tampered.join(",\n    ")
    );
    write_or_compare(
        &format!("{}.tla", module_name("rs_tamper_skip_event")),
        &text,
    );
}

#[test]
fn the_recorder_refuses_what_the_spec_assumes_away() {
    let at_zero = Session::start(Scenario::Ticks(vec![0, 100]), 1, 200, &[0]);
    assert!(matches!(at_zero, Err(TraceError::EventAtZero)));
    let twice = Session::start(Scenario::Ticks(vec![100, 100]), 1, 200, &[0]);
    assert!(matches!(twice, Err(TraceError::TwoEventsAt(100))));
}

#[test]
fn the_expected_outcomes_list_every_module() {
    let mut rows: Vec<String> = RECORDED
        .iter()
        .map(|c| row(&module_name(c.name), "accept"))
        .collect();
    rows.push(row(&module_name("rs_tamper_skip_event"), "reject 4"));
    expected_section("TimelineScrubTraceData_", &rows);
}
