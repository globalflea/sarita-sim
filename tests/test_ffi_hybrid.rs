// Copyright (c) 2026 the Sarita project authors

//! The C interface through its exact C signatures (Rust paths; the umbrella `sarita-ffi` exports them): a run
//! stepped in slices equals the same scenario run by `ScenarioRun` in one call, series and keyframes as buffers,
//! scrub and continue, monitors, and the errors with their JSON details.

#![cfg(feature = "ffi")]

mod scenario_support;

use sarita_core::ffi::rng::{sarita_core_rng_free, sarita_core_rng_new};
use sarita_core::ffi::{
    SaritaBuffer, SaritaStatus, sarita_buffer_free, sarita_last_error_detail_json,
    sarita_string_free,
};
use sarita_sim::ffi::*;
use sarita_sim::scenario::{RunOutcome, ScenarioRun};
use scenario_support::{ball_scenario, var};
use serde_json::{Value, json};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn scenario() -> CString {
    let run =
        json!({ "until_us": 3000000, "sample_interval_us": 10000, "keyframe_interval_us": 500000 });
    CString::new(ball_scenario(run, true).to_string()).expect("C string")
}

/// Takes an owned string from the library.
unsafe fn take(ptr: *mut c_char) -> String {
    assert!(!ptr.is_null());
    // SAFETY: a NUL-terminated string returned by the library, freed once below.
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .expect("UTF-8")
        .to_string();
    // SAFETY: returned by the library, not freed before.
    unsafe { sarita_string_free(ptr) };
    s
}

unsafe fn detail() -> Value {
    // SAFETY: reads the calling thread's error slot.
    serde_json::from_str(&unsafe { take(sarita_last_error_detail_json()) }).expect("detail JSON")
}

unsafe fn f64s(buffer: &mut SaritaBuffer) -> Vec<f64> {
    // SAFETY: an F64 buffer from the library: `len` doubles at `data` (or empty).
    let v = if buffer.len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(buffer.data.cast::<f64>(), buffer.len) }.to_vec()
    };
    // SAFETY: returned by the library, unchanged.
    assert_eq!(unsafe { sarita_buffer_free(buffer) }, SaritaStatus::Ok);
    v
}

unsafe fn series(sim: *mut SaritaSimHybrid, var: &str) -> Vec<f64> {
    let (system, name) = (
        CString::new("ball").expect("c"),
        CString::new(var).expect("c"),
    );
    let mut b = SaritaBuffer::empty();
    // SAFETY: live handle, NUL-terminated strings, writable buffer.
    assert_eq!(
        unsafe { sarita_sim_hybrid_series(sim, system.as_ptr(), name.as_ptr(), &raw mut b) },
        SaritaStatus::Ok
    );
    // SAFETY: the buffer just returned.
    unsafe { f64s(&mut b) }
}

unsafe fn step_to_end(sim: *mut SaritaSimHybrid, slice: u64) -> SaritaSimRunStatus {
    let mut status = SaritaSimRunStatus::Suspended;
    while status == SaritaSimRunStatus::Suspended {
        // SAFETY: live handle, writable status.
        assert_eq!(
            unsafe { sarita_sim_hybrid_step(sim, slice, &raw mut status) },
            SaritaStatus::Ok
        );
    }
    status
}

#[test]
fn a_run_through_the_c_interface_equals_the_rust_run_and_scrubs_back() {
    let mut reference =
        ScenarioRun::from_json(scenario().to_str().expect("utf8")).expect("scenario");
    assert_eq!(reference.step(None).expect("run"), RunOutcome::Finished);
    // SAFETY: every call follows the header's contract; every owned result is freed once.
    unsafe {
        let mut sim = std::ptr::null_mut();
        assert_eq!(
            sarita_sim_hybrid_create(scenario().as_ptr(), &raw mut sim),
            SaritaStatus::Ok
        );
        assert_eq!(step_to_end(sim, 25), SaritaSimRunStatus::Finished);
        let mut t = 0;
        assert_eq!(sarita_sim_hybrid_time(sim, &raw mut t), SaritaStatus::Ok);
        assert_eq!(t, 3_000_000_000);
        let first = series(sim, "y");
        assert_eq!(first, reference.series("ball", "y").expect("y"));
        let mut kf = SaritaBuffer::empty();
        assert_eq!(
            sarita_sim_hybrid_keyframe_times(sim, &raw mut kf),
            SaritaStatus::Ok
        );
        let times = std::slice::from_raw_parts(kf.data.cast::<u64>(), kf.len).to_vec();
        assert_eq!(sarita_buffer_free(&raw mut kf), SaritaStatus::Ok);
        assert_eq!(
            times,
            (0..=6).map(|k| k * 500_000_000).collect::<Vec<u64>>()
        );
        let mut status = SaritaSimRunStatus::Suspended;
        while status == SaritaSimRunStatus::Suspended {
            assert_eq!(
                sarita_sim_hybrid_scrub(sim, 1_250_000_000, 7, &raw mut status),
                SaritaStatus::Ok
            );
        }
        assert_eq!(status, SaritaSimRunStatus::Finished);
        assert_eq!(series(sim, "y").len(), 126, "samples up to 1.25 s");
        assert_eq!(step_to_end(sim, 0), SaritaSimRunStatus::Finished);
        assert_eq!(
            series(sim, "y"),
            first,
            "scrubbed and continued equals the first run"
        );
        let summary: Value = serde_json::from_str(&take({
            let mut s = std::ptr::null_mut();
            assert_eq!(
                sarita_sim_hybrid_summary_json(sim, &raw mut s),
                SaritaStatus::Ok
            );
            s
        }))
        .expect("summary");
        assert_eq!(
            (summary["schema"].as_u64(), summary["status"].as_str()),
            (Some(1), Some("finished"))
        );
        assert_eq!(summary["systems"][0]["stored"], json!(["y", "v"]));

        let monitor = json!({ "schema": 1, "name": "high", "signals": [{ "name": "h", "value": var("ball", "height") }],
            "invariants": [{ "kind": "at_most", "name": "h ≤ 0.5", "value": { "signal": "h" }, "limit": 0.5 }] });
        let monitor = CString::new(monitor.to_string()).expect("c");
        let mut index = 99;
        assert_eq!(
            sarita_sim_hybrid_monitor_add(sim, monitor.as_ptr(), &raw mut index),
            SaritaStatus::Ok
        );
        assert_eq!(index, 0);
        assert_eq!(
            sarita_sim_hybrid_scrub(sim, 1_000_000_000, 0, &raw mut status),
            SaritaStatus::Ok
        );
        assert_eq!(step_to_end(sim, 0), SaritaSimRunStatus::Finished);
        let mut s = std::ptr::null_mut();
        assert_eq!(
            sarita_sim_hybrid_monitor_status_json(sim, &raw mut s),
            SaritaStatus::Ok
        );
        let report: Value = serde_json::from_str(&take(s)).expect("status");
        assert_eq!(report["monitors"][0]["verdicts"][0]["verdict"], "violated");
        assert_eq!(sarita_sim_hybrid_free(sim), SaritaStatus::Ok);
    }
}

#[test]
fn errors_carry_codes_and_json_details() {
    // SAFETY: every call follows the header's contract (invalid inputs are what is tested); owned results freed.
    unsafe {
        let mut sim = std::ptr::null_mut();
        let bad = CString::new(r#"{"schema":1,"run":{"until_us":"soon","sample_interval_us":1}}"#)
            .expect("c");
        assert_eq!(
            sarita_sim_hybrid_create(bad.as_ptr(), &raw mut sim),
            SaritaStatus::Parse
        );
        assert!(sim.is_null());
        assert_eq!(detail()["path"], "run.until_us");
        let invalid =
            CString::new(r#"{"schema":1,"run":{"until_us":1,"sample_interval_us":0}}"#).expect("c");
        assert_eq!(
            sarita_sim_hybrid_create(invalid.as_ptr(), &raw mut sim),
            SaritaStatus::InvalidArgument
        );
        assert_eq!(detail()["kind"], "invalid_interval");
        assert_eq!(
            sarita_sim_hybrid_create(scenario().as_ptr(), std::ptr::null_mut()),
            SaritaStatus::NullPointer
        );

        assert_eq!(
            sarita_sim_hybrid_create(scenario().as_ptr(), &raw mut sim),
            SaritaStatus::Ok
        );
        let mut kf = 0;
        assert_eq!(
            sarita_sim_hybrid_capture_keyframe(sim, &raw mut kf),
            SaritaStatus::Execution
        );
        assert_eq!(detail()["kind"], "no_run");
        let (ball, nope) = (
            CString::new("ball").expect("c"),
            CString::new("nope").expect("c"),
        );
        let mut b = SaritaBuffer::empty();
        assert_eq!(
            sarita_sim_hybrid_series(sim, ball.as_ptr(), nope.as_ptr(), &raw mut b),
            SaritaStatus::NotFound
        );
        let mut status = SaritaSimRunStatus::Finished;
        assert_eq!(
            sarita_sim_hybrid_scrub(sim, 1_500, 0, &raw mut status),
            SaritaStatus::InvalidArgument
        );
        assert_eq!(detail()["kind"], "not_whole_micros");
        assert_eq!(
            sarita_sim_hybrid_step(sim, 10, &raw mut status),
            SaritaStatus::Ok
        );
        assert_eq!(status, SaritaSimRunStatus::Suspended);
        assert_eq!(
            sarita_sim_hybrid_scrub(sim, 0, 0, &raw mut status),
            SaritaStatus::Execution
        );
        assert_eq!(detail()["kind"], "already_running");
        assert_eq!(sarita_sim_hybrid_set_paused(sim, true), SaritaStatus::Ok);
        assert_eq!(
            sarita_sim_hybrid_step(sim, 0, &raw mut status),
            SaritaStatus::Ok
        );
        assert_eq!(status, SaritaSimRunStatus::Paused);
        assert_eq!(sarita_sim_hybrid_set_paused(sim, false), SaritaStatus::Ok);
        let mut obs = std::ptr::null_mut();
        assert_eq!(
            sarita_sim_hybrid_drain_observations_json(sim, &raw mut obs),
            SaritaStatus::Ok
        );
        let batch: Value = serde_json::from_str(&take(obs)).expect("observations");
        assert!(!batch["observations"].as_array().expect("array").is_empty());

        let mut rng = std::ptr::null_mut();
        assert_eq!(sarita_core_rng_new(1, &raw mut rng), SaritaStatus::Ok);
        let mut t = 0;
        assert_eq!(
            sarita_sim_hybrid_time(rng.cast(), &raw mut t),
            SaritaStatus::WrongHandleType
        );
        assert_eq!(sarita_core_rng_free(rng), SaritaStatus::Ok);
        assert_eq!(sarita_sim_hybrid_free(sim), SaritaStatus::Ok);
        assert_eq!(
            sarita_sim_hybrid_free(std::ptr::null_mut()),
            SaritaStatus::Ok
        );
    }
}
