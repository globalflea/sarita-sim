// Copyright (c) 2026 the Sarita project authors

//! Exploration through the C signatures: the networked PID loop written as
//! a scenario document gives the counts of `test_hybrid_exploration.rs` (and of the hand-written model, run here
//! too); a counterexample replayed by `sarita_sim_hybrid_create_replay` violates the property at the same time,
//! and can be scrubbed. Cancelling and option errors: `test_ffi_explore_cancel.rs`.

#![cfg(all(feature = "ffi", feature = "hybrid"))]

mod explore_support;
mod hybrid_monitor_support;
mod scenario_support;

use explore_support::{cstr, explore, take};
use hybrid_monitor_support::ms;
use hybrid_monitor_support::pid::{ActuationLink, networked_pid as hand_written};
use sarita_core::ffi::SaritaStatus;
use sarita_sim::ffi::*;
use sarita_sim::{ExplorationStrategy, ScheduleExplorer};
use scenario_support::gate6::{bounded, networked_pid};
use serde_json::{Value, json};

fn site_counts(report: &Value) -> Vec<(u64, u64)> {
    let sites = report["sites"].as_array().expect("sites");
    assert_eq!(sites.len(), 1);
    assert_eq!(
        sites[0]["point"],
        json!({ "kind": "custom", "site": "pid->plant", "arity": 2 })
    );
    sites[0]["outcomes"]
        .as_array()
        .expect("outcomes")
        .iter()
        .map(|p| (p[0].as_u64().expect("o"), p[1].as_u64().expect("n")))
        .collect()
}

#[test]
fn the_natural_run_settles_and_every_single_lost_packet_is_harmless() {
    let report = explore(
        &networked_pid(),
        &bounded(1),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
    assert_eq!(report["schema"], 1);
    assert_eq!(
        (report["completed"].as_bool(), report["cancelled"].as_bool()),
        (Some(true), Some(false))
    );
    assert_eq!(report["stop"], json!({ "reason": "finished" }));
    assert_eq!(report["counterexamples"], json!([]));
    assert_eq!(
        (
            report["max_choice_index_seen"].as_u64(),
            report["runs"].as_u64()
        ),
        (Some(29), Some(31))
    );
    assert_eq!(site_counts(&report), [(0, 31 * 30 - 30), (1, 30)]);
}

#[test]
fn two_consecutive_lost_packets_break_settling_as_in_the_hand_written_model() {
    let report = explore(
        &networked_pid(),
        &bounded(2),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
    let cx = &report["counterexamples"][0];
    let deviations = cx["deviations"].as_array().expect("deviations");
    let indices: Vec<u64> = deviations
        .iter()
        .map(|d| d["index"].as_u64().expect("i"))
        .collect();
    assert_eq!(indices, [0, 1]);
    assert!(
        deviations
            .iter()
            .all(|d| d["outcome"] == 1 && d["point"]["site"] == "pid->plant")
    );
    let likelihood = cx["likelihood"].as_f64().expect("likelihood");
    assert!((likelihood - 1e-4).abs() <= 1e-18, "{likelihood}");
    assert_eq!(cx["property"], "settles");
    assert_eq!(cx["time_ns"].as_u64(), Some(ms(200).ticks()));
    assert_eq!(cx["minimal"], true);
    assert_eq!(
        report["stop"],
        json!({ "reason": "counterexample", "schedule": cx["schedule"] })
    );

    // The hand-written model of gate 6 (choose_bernoulli on the same site, kind MeshDrop) finds the same.
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations: 2,
        max_choice_index: 500,
    };
    let reference = ScheduleExplorer::new(strategy, 11)
        .explore(&mut hand_written(ActuationLink::ChooseBernoulli))
        .unwrap();
    let rcx = &reference.counterexamples[0];
    assert_eq!(report["runs"].as_u64(), Some(reference.runs as u64));
    assert_eq!(
        report["minimisation_runs"].as_u64(),
        Some(reference.minimisation_runs as u64)
    );
    assert_eq!(cx["schedule"].as_u64(), Some(rcx.schedule as u64));
    assert_eq!(cx["time_ns"].as_u64(), rcx.failure.time.map(|t| t.ticks()));
    let outcomes: Vec<u64> = cx["choice_log"]["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|e| e["outcome"].as_u64().expect("o"))
        .collect();
    assert_eq!(
        outcomes,
        rcx.log
            .outcomes()
            .iter()
            .map(|&o| o as u64)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        cx["choice_log"]["initialState"],
        serde_json::to_value(rcx.log.initial_state).unwrap()
    );
}

/// Found by the Swift package's tests: the counters were written only by the stop check, which runs
/// before each run, so after the call the handle showed one search run fewer than the report.
#[test]
fn the_progress_handle_holds_the_reports_counts_after_the_call() {
    let mut progress = std::ptr::null_mut();
    // SAFETY: writable out.
    assert_eq!(
        unsafe { sarita_sim_explore_progress_new(&raw mut progress) },
        SaritaStatus::Ok
    );
    let mut counts = Vec::new();
    for max_deviations in [1, 2] {
        let report = explore(
            &networked_pid(),
            &bounded(max_deviations),
            std::ptr::null_mut(),
            progress,
        );
        let (mut runs, mut minimisation_runs) = (0, 0);
        // SAFETY: live progress handle, writable outs.
        assert_eq!(
            unsafe {
                sarita_sim_explore_progress_get(progress, &raw mut runs, &raw mut minimisation_runs)
            },
            SaritaStatus::Ok
        );
        assert_eq!(
            (Some(runs), Some(minimisation_runs)),
            (
                report["runs"].as_u64(),
                report["minimisation_runs"].as_u64()
            )
        );
        counts.push((runs, minimisation_runs));
    }
    assert_eq!(counts[0], (31, 0));
    assert!(counts[1].1 > 0, "{counts:?}");
    // SAFETY: live handle, no call holds it.
    assert_eq!(
        unsafe { sarita_sim_explore_progress_free(progress) },
        SaritaStatus::Ok
    );
}

unsafe fn step_to_end(sim: *mut SaritaSimHybrid) -> SaritaSimRunStatus {
    let mut status = SaritaSimRunStatus::Suspended;
    while status == SaritaSimRunStatus::Suspended {
        // SAFETY: live handle, writable status.
        assert_eq!(
            unsafe { sarita_sim_hybrid_step(sim, 500, &raw mut status) },
            SaritaStatus::Ok
        );
    }
    status
}

unsafe fn monitor_status(sim: *mut SaritaSimHybrid) -> Value {
    let mut out = std::ptr::null_mut();
    // SAFETY: live handle, writable out.
    assert_eq!(
        unsafe { sarita_sim_hybrid_monitor_status_json(sim, &raw mut out) },
        SaritaStatus::Ok
    );
    // SAFETY: the string just returned.
    serde_json::from_str(&unsafe { take(out) }).expect("status JSON")
}

#[test]
fn a_replayed_counterexample_violates_at_the_same_time_and_scrubs() {
    let scenario = networked_pid();
    let report = explore(
        &scenario,
        &bounded(2),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
    let cx = &report["counterexamples"][0];
    let (doc, log) = (cstr(&scenario), cstr(cx));
    let mut sim = std::ptr::null_mut();
    // SAFETY: NUL-terminated documents, writable out; every handle freed once.
    unsafe {
        assert_eq!(
            sarita_sim_hybrid_create_replay(doc.as_ptr(), log.as_ptr(), &raw mut sim),
            SaritaStatus::Ok
        );
        assert_eq!(step_to_end(sim), SaritaSimRunStatus::StoppedByMonitor);
        let first = monitor_status(sim)["monitors"][0]["first_violation"].clone();
        assert_eq!(
            (first["name"].as_str(), first["time_ns"].as_u64()),
            (Some("settles"), cx["time_ns"].as_u64())
        );
        // Scrub back before the faults (keyframe at 0) and forward again: the same violation, at the same time.
        let mut status = SaritaSimRunStatus::Suspended;
        while status == SaritaSimRunStatus::Suspended {
            assert_eq!(
                sarita_sim_hybrid_scrub(sim, 0, 500, &raw mut status),
                SaritaStatus::Ok
            );
        }
        assert_eq!(step_to_end(sim), SaritaSimRunStatus::StoppedByMonitor);
        let again = monitor_status(sim)["monitors"][0]["first_violation"].clone();
        assert_eq!(again, first);
        // The run goes on after the stop (natural outcomes once the log is used up) to its end.
        assert_eq!(step_to_end(sim), SaritaSimRunStatus::Finished);
        assert_eq!(sarita_sim_hybrid_free(sim), SaritaStatus::Ok);

        // A log of the counterexample object itself, or its `choice_log`, both work; garbage does not.
        let bare = cstr(&cx["choice_log"]);
        assert_eq!(
            sarita_sim_hybrid_create_replay(doc.as_ptr(), bare.as_ptr(), &raw mut sim),
            SaritaStatus::Ok
        );
        assert_eq!(sarita_sim_hybrid_free(sim), SaritaStatus::Ok);
        let junk = cstr(&json!({ "version": 1 }));
        assert_eq!(
            sarita_sim_hybrid_create_replay(doc.as_ptr(), junk.as_ptr(), &raw mut sim),
            SaritaStatus::Parse
        );
    }
}
