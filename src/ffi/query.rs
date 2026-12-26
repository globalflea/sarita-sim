// Copyright (c) 2026 the Sarita project authors

//! `sarita_sim_hybrid_*`: series, keyframes, scrub, monitors.

use std::os::raw::c_char;

use super::{SaritaSimHybrid, SaritaSimRunStatus, budget, ffi_error, json_error};
use crate::scenario::MonitorDocument;
use crate::time::VirtualTime;
use sarita_core::ffi::{
    FfiError, SaritaBuffer, SaritaStatus, borrow_str, check_out, ffi_call, owned_c_string,
    with_handle, write_out,
};

/// Writes the stored series of `variable` of the system at path `system` (`/` between levels) to `*out` as a new
/// `SARITA_BUFFER_KIND_F64` buffer, one value per sample; free it with `sarita_buffer_free`.
///
/// Errors: `SARITA_STATUS_NOT_FOUND` for an unknown system or a variable it does not store.
///
/// # Safety
/// `sim` must be null or a live handle; `system` and `variable` null or NUL-terminated; `out` null or valid for
/// writing a `SaritaBuffer`.
pub unsafe extern "C" fn sarita_sim_hybrid_series(
    sim: *mut SaritaSimHybrid,
    system: *const c_char,
    variable: *const c_char,
    out: *mut SaritaBuffer,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees both are null or NUL-terminated and valid during the call.
        let (system, variable) = unsafe {
            (
                borrow_str(system, "system")?,
                borrow_str(variable, "variable")?,
            )
        };
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let values = unsafe {
            with_handle(sim, |run| {
                run.series(system, variable)
                    .map(<[f64]>::to_vec)
                    .map_err(ffi_error)
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaBuffer::from_f64(values), "out") }
    })
}

/// Writes the sample times (seconds) of the store of the system at `system` to `*out` as a new `F64` buffer.
///
/// # Safety
/// As for `sarita_sim_hybrid_series`.
pub unsafe extern "C" fn sarita_sim_hybrid_series_times(
    sim: *mut SaritaSimHybrid,
    system: *const c_char,
    out: *mut SaritaBuffer,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `system` is null or NUL-terminated and valid during the call.
        let system = unsafe { borrow_str(system, "system") }?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let values = unsafe {
            with_handle(sim, |run| {
                run.series_times(system)
                    .map(<[f64]>::to_vec)
                    .map_err(ffi_error)
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaBuffer::from_f64(values), "out") }
    })
}

/// Writes the times (ns, ascending) of the keyframes held to `*out` as a new `SARITA_BUFFER_KIND_U64` buffer.
///
/// # Safety
/// `sim` must be null or a live handle; `out` null or valid for writing a `SaritaBuffer`.
pub unsafe extern "C" fn sarita_sim_hybrid_keyframe_times(
    sim: *mut SaritaSimHybrid,
    out: *mut SaritaBuffer,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let times = unsafe { with_handle(sim, |run| Ok(run.keyframe_times())) }?;
        let ns = times.iter().map(VirtualTime::ticks).collect();
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaBuffer::from_u64(ns), "out") }
    })
}

/// Captures a keyframe now (between calls) and writes its time in ns to `*out_ns`.
///
/// Errors: `SARITA_STATUS_EXECUTION` (detail `kind`: `already_running` while a run or scrub is suspended,
/// `no_run` before the first step).
///
/// # Safety
/// `sim` must be null or a live handle; `out_ns` null or valid for writing.
pub unsafe extern "C" fn sarita_sim_hybrid_capture_keyframe(
    sim: *mut SaritaSimHybrid,
    out_ns: *mut u64,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out_ns, "out_ns")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let t = unsafe { with_handle(sim, |run| run.capture_keyframe().map_err(ffi_error)) }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out_ns, t.ticks(), "out_ns") }
    })
}

/// Moves the run to `target_ns` (a whole µs): restores the nearest keyframe at or before it and replays, at most
/// `max_steps` steps per call (0: no limit). `SUSPENDED`: call again with the same target. `FINISHED`: the run is
/// at the target; `step` continues it.
///
/// Errors: `SARITA_STATUS_NOT_FOUND` (no keyframe at or before the target), `SARITA_STATUS_INVALID_ARGUMENT`
/// (not a whole µs), `SARITA_STATUS_EXECUTION` (`already_running` while a run is suspended: step it to the end
/// or scrub there).
///
/// # Safety
/// `sim` must be null or a live handle; `out` null or valid for writing.
pub unsafe extern "C" fn sarita_sim_hybrid_scrub(
    sim: *mut SaritaSimHybrid,
    target_ns: u64,
    max_steps: u64,
    out: *mut SaritaSimRunStatus,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        let target = VirtualTime::from_ticks(target_ns);
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let outcome = unsafe {
            with_handle(sim, |run| {
                run.scrub(target, budget(max_steps)).map_err(ffi_error)
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, SaritaSimRunStatus::from(outcome), "out") }
    })
}

/// Attaches a monitor (JSON, schema 1) and writes its index to `*out_index`. A monitor
/// attached after keyframes exist restarts fresh when a scrub restores one of them.
///
/// Errors: `SARITA_STATUS_PARSE` / `SARITA_STATUS_INVALID_ARGUMENT` with the JSON path in the detail.
///
/// # Safety
/// `sim` must be null or a live handle; `monitor_json` null or NUL-terminated; `out_index` null or valid for
/// writing.
pub unsafe extern "C" fn sarita_sim_hybrid_monitor_add(
    sim: *mut SaritaSimHybrid,
    monitor_json: *const c_char,
    out_index: *mut u32,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out_index, "out_index")?;
        // SAFETY: the caller guarantees `monitor_json` is null or NUL-terminated and valid during the call.
        let text = unsafe { borrow_str(monitor_json, "monitor_json") }?;
        let doc = MonitorDocument::from_json(text).map_err(ffi_error)?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let index = unsafe { with_handle(sim, |run| run.add_monitor(doc).map_err(ffi_error)) }?;
        let index =
            u32::try_from(index).map_err(|_| FfiError::invalid_argument("too many monitors"))?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out_index, index, "out_index") }
    })
}

/// Writes every monitor's status (JSON, schema 1: per monitor `name`, `observations`, `first_violation`,
/// `verdicts` with `name`, `verdict`, `margin`, `scope`, `time_ns`, `explanation`) to `*out` as an owned string.
///
/// # Safety
/// `sim` must be null or a live handle; `out` null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_hybrid_monitor_status_json(
    sim: *mut SaritaSimHybrid,
    out: *mut *mut c_char,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees `sim` is null or a handle; `with_handle` checks it.
        let text = unsafe {
            with_handle(sim, |run| {
                let report = run
                    .monitor_status()
                    .map_err(|e| FfiError::new(SaritaStatus::Execution, e.to_string()))?;
                serde_json::to_string(&report).map_err(|e| json_error(&e))
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, owned_c_string(&text), "out") }
    })
}
