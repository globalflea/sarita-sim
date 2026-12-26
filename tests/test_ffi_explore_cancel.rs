// Copyright (c) 2026 the Sarita project authors

//! Cancelling an exploration through the C signatures from a second thread (the cancel token and the progress
//! handle are shared handles), and option errors with their JSON paths.

#![cfg(all(feature = "ffi", feature = "hybrid"))]

mod explore_support;
mod scenario_support;

use explore_support::{cstr, explore, take};
use sarita_core::ffi::cancel::{
    sarita_cancel_token_cancel, sarita_cancel_token_free, sarita_cancel_token_new,
};
use sarita_core::ffi::{SaritaCancelToken, SaritaStatus};
use sarita_sim::ffi::*;
use scenario_support::gate6::networked_pid;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Raw handles moved to the exploring thread (the test keeps them alive until it is joined).
struct Handles(*mut SaritaCancelToken, *mut SaritaSimExploreProgress);
// SAFETY: both are shared handles (atomics), usable from any thread at once.
unsafe impl Send for Handles {}

#[test]
fn cancelling_from_another_thread_stops_promptly_with_a_partial_report() {
    let (mut token, mut progress) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: writable outs.
    unsafe {
        assert_eq!(sarita_cancel_token_new(&raw mut token), SaritaStatus::Ok);
        assert_eq!(
            sarita_sim_explore_progress_new(&raw mut progress),
            SaritaStatus::Ok
        );
    }
    // Every schedule with up to three drops, not minimised: about 4 500 runs, far more than can be made before the
    // cancel arrives, so the search cannot finish first however the threads are scheduled.
    let options = json!({ "schema": 1, "strategy": { "kind": "deviation_bounded", "max_deviations": 3,
        "max_choice_index": 500 }, "stop_at_first": false, "minimise": false, "slice_steps": 50 });
    let handles = Handles(token, progress);
    let worker = std::thread::spawn(move || {
        let handles = handles;
        explore(&networked_pid(), &options, handles.0, handles.1)
    });
    let runs = |progress| {
        let (mut runs, mut minimisation) = (0, 0);
        // SAFETY: live progress handle, read while the exploration writes it; writable outs.
        let status = unsafe {
            sarita_sim_explore_progress_get(progress, &raw mut runs, &raw mut minimisation)
        };
        assert_eq!(status, SaritaStatus::Ok);
        runs
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while runs(progress) < 3 {
        assert!(
            Instant::now() < deadline,
            "the exploration does not progress"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // SAFETY: live handles, used concurrently with the exploration on purpose.
    let cancelled_at = unsafe {
        assert_eq!(
            sarita_cancel_token_free(token),
            SaritaStatus::HandleBusy,
            "held by the exploration"
        );
        assert_eq!(
            sarita_sim_explore_progress_free(progress),
            SaritaStatus::HandleBusy
        );
        assert_eq!(sarita_cancel_token_cancel(token), SaritaStatus::Ok);
        Instant::now()
    };
    let report = worker.join().expect("worker");
    let latency = cancelled_at.elapsed();
    assert!(latency < Duration::from_secs(5), "took {latency:?} to stop");
    assert_eq!(
        (report["cancelled"].as_bool(), report["completed"].as_bool()),
        (Some(true), Some(false))
    );
    assert_eq!(report["stop"], json!({ "reason": "cancelled" }));
    let made = report["runs"].as_u64().expect("runs");
    assert!(
        (3..100).contains(&made),
        "{made} runs before the cancel took effect"
    );
    assert!(
        report["coverage"]
            .as_str()
            .expect("coverage")
            .contains("stopped by the caller")
    );
    assert!(runs(progress) >= made);
    // SAFETY: the exploration returned; each handle freed once.
    unsafe {
        assert_eq!(sarita_sim_explore_progress_free(progress), SaritaStatus::Ok);
        assert_eq!(sarita_cancel_token_free(token), SaritaStatus::Ok);
    }
}

#[test]
fn bad_options_name_their_path() {
    let scenario = cstr(&networked_pid());
    for (options, code, path) in [
        (
            json!({ "schema": 1, "strategy": { "kind": "sideways" } }),
            SaritaStatus::Parse,
            "strategy.kind",
        ),
        (
            json!({ "schema": 2, "strategy": { "kind": "exhaustive", "max_choice_index": 3 } }),
            SaritaStatus::InvalidArgument,
            "schema",
        ),
        (
            json!({ "schema": 1, "strategy": { "kind": "exhaustive", "max_choice_index": 3 }, "slice_steps": 0 }),
            SaritaStatus::InvalidArgument,
            "slice_steps",
        ),
    ] {
        let options = cstr(&options);
        let mut out = std::ptr::null_mut();
        // SAFETY: NUL-terminated documents, writable out; reads this thread's error slot.
        unsafe {
            let status = sarita_sim_explore(
                scenario.as_ptr(),
                options.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut out,
            );
            assert_eq!(status, code);
            assert!(out.is_null());
            let detail: Value =
                serde_json::from_str(&take(sarita_core::ffi::sarita_last_error_detail_json()))
                    .expect("detail");
            assert_eq!(detail["path"], path, "{detail}");
        }
    }
    let options = cstr(
        &json!({ "schema": 1, "strategy": { "kind": "random", "runs": 2, "flip_probability": 2.0 } }),
    );
    let mut out = std::ptr::null_mut();
    // SAFETY: as above.
    let status = unsafe {
        sarita_sim_explore(
            scenario.as_ptr(),
            options.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut out,
        )
    };
    assert_eq!(
        status,
        SaritaStatus::InvalidArgument,
        "the explorer refuses a probability above 1"
    );
}
