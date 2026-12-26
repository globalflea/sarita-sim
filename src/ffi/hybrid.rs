// Copyright (c) 2026 the Sarita project authors

//! `sarita_sim_hybrid_*`: create, step, step_until, time, summary, observations, pause, free.

use std::os::raw::c_char;

use super::{SaritaSimHybrid, SaritaSimRunStatus, budget, ffi_error, json_error};
use crate::scenario::ScenarioRun;
use crate::time::VirtualTime;
use sarita_core::ffi::{
    SaritaStatus, borrow_str, check_out, ffi_call, free_handle, new_handle, owned_c_string,
    with_handle, write_out,
};

/// Creates a scenario run from a scenario document (JSON, schema 1) and writes the handle
/// to `*out`. Free it with `sarita_sim_hybrid_free`.
///
/// Errors: `SARITA_STATUS_PARSE` (detail: `path`, `line`, `column`); `SARITA_STATUS_INVALID_ARGUMENT` for a
/// document that does not validate or a model that cannot be built (detail: `path`, `kind`).
///
/// # Safety
/// `scenario_json` must be null or NUL-terminated; `out` must be null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_hybrid_create(
    scenario_json: *const c_char,
    out: *mut *mut SaritaSimHybrid,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `scenario_json` is null or NUL-terminated and valid during the call.
        let text = unsafe { borrow_str(scenario_json, "scenario_json") }?;
        let run = ScenarioRun::from_json(text).map_err(ffi_error)?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, new_handle::<SaritaSimHybrid>(run), "out") }
    })
}

/// Runs on for at most `max_steps` steps (handler steps plus integration attempts; 0: no limit) and writes how the
/// call ended to `*out`. After `FINISHED` a step does nothing and returns `FINISHED`; after `STOPPED` or
/// `STOPPED_BY_MONITOR` it resumes.
///
/// Errors: `SARITA_STATUS_EXECUTION` (detail `kind`: `zeno_limit`, `handler`, `already_running`, …); the run is then
/// gone and the next step starts a new session at the clock's time.
///
/// # Safety
/// `sim` must be null or a live handle; `out` must be null or valid for writing.
pub unsafe extern "C" fn sarita_sim_hybrid_step(
    sim: *mut SaritaSimHybrid,
    max_steps: u64,
    out: *mut SaritaSimRunStatus,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let outcome =
            unsafe { with_handle(sim, |run| run.step(budget(max_steps)).map_err(ffi_error)) }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaSimRunStatus::from(outcome), "out") }
    })
}

/// Runs on until `time_ns` (a whole µs; capped at the run's end) for at most `max_steps` steps (0: no limit) and
/// writes how the call ended to `*out`: `FINISHED` when the clock is at the target (or the end), `SUSPENDED` (call
/// again; a suspended run is first continued to the target it started with, so a pacer may pass a later target),
/// `PAUSED`, `STOPPED`, `STOPPED_BY_MONITOR` as for `sarita_sim_hybrid_step`. A target at or before the clock's
/// time does nothing and returns `FINISHED`. Stepping to the end in pieces gives the same series as one step.
///
/// Errors: `SARITA_STATUS_INVALID_ARGUMENT` (detail `kind` `not_whole_micros`); otherwise as
/// `sarita_sim_hybrid_step`.
///
/// # Safety
/// `sim` must be null or a live handle; `out` must be null or valid for writing.
pub unsafe extern "C" fn sarita_sim_hybrid_step_until(
    sim: *mut SaritaSimHybrid,
    time_ns: u64,
    max_steps: u64,
    out: *mut SaritaSimRunStatus,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        let target = VirtualTime::from_ticks(time_ns);
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let outcome = unsafe {
            with_handle(sim, |run| {
                run.step_until(target, budget(max_steps)).map_err(ffi_error)
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaSimRunStatus::from(outcome), "out") }
    })
}

/// Writes the clock's time in ns to `*out_ns`.
///
/// # Safety
/// `sim` must be null or a live handle; `out_ns` must be null or valid for writing.
pub unsafe extern "C" fn sarita_sim_hybrid_time(
    sim: *mut SaritaSimHybrid,
    out_ns: *mut u64,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out_ns, "out_ns")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let t = unsafe { with_handle(sim, |run| Ok(run.time().ticks())) }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out_ns, t, "out_ns") }
    })
}

/// Writes the run's summary (JSON, schema 1: `time_ns`, `until_ns`, `status`, `running`, `paused`, `last_run`,
/// `keyframes`, `pending_observations`, `monitors`, `systems` with what each stores) to `*out` as an owned string;
/// free it with `sarita_string_free`.
///
/// # Safety
/// `sim` must be null or a live handle; `out` must be null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_hybrid_summary_json(
    sim: *mut SaritaSimHybrid,
    out: *mut *mut c_char,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let text = unsafe {
            with_handle(sim, |run| {
                serde_json::to_string(&run.summary()).map_err(|e| json_error(&e))
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, owned_c_string(&text), "out") }
    })
}

/// Writes the observations since the last drain (JSON, schema 1: `dropped`, `observations` with `time_ns`, `point`
/// (`event` with `sequence`, `tag`, `description`; `discrete`; `sample` with `index`) and `choice_index`) to `*out`
/// as an owned string and empties the log. After a scrub the replay's observations follow (time goes back).
///
/// # Safety
/// `sim` must be null or a live handle; `out` must be null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_hybrid_drain_observations_json(
    sim: *mut SaritaSimHybrid,
    out: *mut *mut c_char,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let text = unsafe {
            with_handle(sim, |run| {
                serde_json::to_string(&run.drain_observations()).map_err(|e| json_error(&e))
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, owned_c_string(&text), "out") }
    })
}

/// Pauses (`paused` true) or resumes the clock. A step then returns `PAUSED` where the bridge must move the clock.
///
/// # Safety
/// `sim` must be null or a live handle.
pub unsafe extern "C" fn sarita_sim_hybrid_set_paused(
    sim: *mut SaritaSimHybrid,
    paused: bool,
) -> SaritaStatus {
    ffi_call(|| {
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        unsafe {
            with_handle(sim, |run| {
                run.set_paused(paused);
                Ok(())
            })
        }
    })
}

/// Frees a scenario run. Null is a no-op. Refused (nothing freed) for a handle of another type or one in use by
/// another caller. A poisoned handle can be freed.
///
/// # Safety
/// `sim` must be null or a live handle; it must not be used after a successful free.
pub unsafe extern "C" fn sarita_sim_hybrid_free(sim: *mut SaritaSimHybrid) -> SaritaStatus {
    // SAFETY: the caller guarantees `sim` is null or a handle; `free_handle` checks it.
    ffi_call(|| unsafe { free_handle(sim) })
}
