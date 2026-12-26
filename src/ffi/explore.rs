// Copyright (c) 2026 the Sarita project authors

//! `sarita_sim_explore`, its progress handle `SaritaSimExploreProgress`, and
//! `sarita_sim_hybrid_create_replay`, which turns a counterexample's choice log into a run.
//!
//! An exploration is one blocking call: the caller runs it on a background thread, reads its progress from
//! any thread through a progress handle, and stops it from any thread through a `SaritaCancelToken`. Both are
//! shared handles (atomics): using them never makes the call, or each other, busy.

use std::os::raw::c_char;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{SaritaSimHybrid, ffi_error};
use crate::explorer::Progress;
use crate::scenario::ScenarioRegistry;
use crate::scenario::{
    ExploreOptions, ScenarioDocument, ScenarioRun, choice_log_from_json, explore,
};
use sarita_core::ffi::{
    FfiResult, HandleKind, SaritaCancelToken, SaritaStatus, borrow_str, check_out, ffi_call,
    free_handle, new_handle, owned_c_string, with_cancel_token, with_shared_handle, write_out,
};

/// Opaque progress of a running exploration: search runs and minimisation runs made so far. Created with
/// `sarita_sim_explore_progress_new`, freed with `sarita_sim_explore_progress_free`. Like the cancel token it may
/// be read by one thread while the exploration that was given it writes it on another.
pub struct SaritaSimExploreProgress {
    _private: [u8; 0],
}

/// The counters behind a progress handle.
#[derive(Debug, Default)]
pub struct ExploreProgress {
    runs: AtomicU64,
    minimisation_runs: AtomicU64,
}

impl ExploreProgress {
    fn store(&self, progress: &Progress) {
        let as_u64 = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        self.runs.store(as_u64(progress.runs), Ordering::SeqCst);
        self.minimisation_runs
            .store(as_u64(progress.minimisation_runs), Ordering::SeqCst);
    }
}

impl HandleKind for SaritaSimExploreProgress {
    type Value = ExploreProgress;
    const TAG: u32 = 0x0003_0002;
    const NAME: &'static str = "SaritaSimExploreProgress";
}

/// Creates a progress handle (both counters 0) and writes it to `*out`.
///
/// # Safety
/// `out` must be null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_explore_progress_new(
    out: *mut *mut SaritaSimExploreProgress,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        let progress = new_handle::<SaritaSimExploreProgress>(ExploreProgress::default());
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, progress, "out") }
    })
}

/// Writes the search runs and minimisation runs made so far to `*out_runs` and `*out_minimisation_runs`. Any thread,
/// also while the exploration that was given the handle runs. The counts are those the explorer last reported (before
/// each run and between the slices of a run); the final counts are in the report.
///
/// # Safety
/// `progress` must be null or a live handle; both outs null or valid for writing.
pub unsafe extern "C" fn sarita_sim_explore_progress_get(
    progress: *mut SaritaSimExploreProgress,
    out_runs: *mut u64,
    out_minimisation_runs: *mut u64,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out_runs, "out_runs")?;
        check_out(out_minimisation_runs, "out_minimisation_runs")?;
        // SAFETY: the caller guarantees `progress` is null or a handle; `with_shared_handle` checks it.
        let (runs, minimisation) = unsafe {
            with_shared_handle(progress, |p| {
                Ok((
                    p.runs.load(Ordering::SeqCst),
                    p.minimisation_runs.load(Ordering::SeqCst),
                ))
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees they are writable.
        unsafe {
            write_out(out_runs, runs, "out_runs")?;
            write_out(out_minimisation_runs, minimisation, "out_minimisation_runs")
        }
    })
}

/// Frees a progress handle. NULL is a no-op. `SARITA_STATUS_HANDLE_BUSY` (nothing freed) while an exploration that
/// was given it runs.
///
/// # Safety
/// `progress` must be null or a live handle; it must not be used after a successful free.
pub unsafe extern "C" fn sarita_sim_explore_progress_free(
    progress: *mut SaritaSimExploreProgress,
) -> SaritaStatus {
    // SAFETY: the caller guarantees `progress` is null or a handle; `free_handle` checks it.
    ffi_call(|| unsafe { free_handle(progress) })
}

/// Runs `f` with a progress sink (a no-op for a null handle).
///
/// # Safety
/// `progress` must be null or a live handle for the whole call.
unsafe fn with_progress<R>(
    progress: *mut SaritaSimExploreProgress,
    f: impl FnOnce(&dyn Fn(&Progress)) -> FfiResult<R>,
) -> FfiResult<R> {
    if progress.is_null() {
        return f(&|_| {});
    }
    // SAFETY: forwarded from the caller; `with_shared_handle` checks the handle.
    unsafe { with_shared_handle(progress, |p| f(&|progress| p.store(progress))) }
}

/// Explores the scenario document `scenario_json` with the options `options_json` (JSON, schema 1: `strategy`
/// (`kind` `deviation_bounded` with `max_deviations`, `max_choice_index`; `exhaustive` with `max_choice_index`;
/// `random` with `runs`, `flip_probability`, optional `seeds`), optional `seed` (default `run.seed`), `max_runs`,
/// `stop_at_first` (true), `minimise` (true), `deviation_kinds`, `slice_steps` (10 000)) and writes the report
/// (JSON, schema 1) to `*out_report_json`; free it with `sarita_string_free`. The properties are the invariants and
/// formulas of the scenario's monitors.
///
/// Blocking: call it on a background thread. `cancel` (or NULL) stops it from another thread at its next check
/// (before each run and between slices of `slice_steps` steps); the call then returns `SARITA_STATUS_OK` with a
/// partial report marked `"cancelled": true`. `progress` (or NULL) receives the run counts as it goes.
///
/// Errors: `SARITA_STATUS_PARSE` / `SARITA_STATUS_INVALID_ARGUMENT` for either document (detail `path`, `kind`);
/// `SARITA_STATUS_EXECUTION` (detail `kind`: `nondeterministic`, `choice`, `scenario`, …) when the explorer fails.
///
/// # Safety
/// `scenario_json` and `options_json` null or NUL-terminated; `cancel` and `progress` null or live handles that stay
/// live during the call; `out_report_json` null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_explore(
    scenario_json: *const c_char,
    options_json: *const c_char,
    cancel: *mut SaritaCancelToken,
    progress: *mut SaritaSimExploreProgress,
    out_report_json: *mut *mut c_char,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out_report_json, "out_report_json")?;
        // SAFETY: the caller guarantees both are null or NUL-terminated and valid during the call.
        let (scenario, options) = unsafe {
            (
                borrow_str(scenario_json, "scenario_json")?,
                borrow_str(options_json, "options_json")?,
            )
        };
        let document = ScenarioDocument::from_json(scenario).map_err(ffi_error)?;
        let options = ExploreOptions::from_json(options).map_err(ffi_error)?;
        let registry = ScenarioRegistry::built_in();
        // SAFETY: the caller guarantees both handles are null or live for the whole call.
        let text = unsafe {
            with_cancel_token(cancel, |cancelled| {
                with_progress(progress, |report_progress| {
                    let mut should_stop = |p: &Progress| {
                        report_progress(p);
                        cancelled()
                    };
                    let report = explore(&document, &options, &registry, &mut should_stop)
                        .map_err(ffi_error)?;
                    // The stop check runs before each run, so it never saw the last one: store the final counts.
                    report_progress(&Progress {
                        runs: report.runs,
                        minimisation_runs: report.minimisation_runs,
                    });
                    report.to_json().map_err(ffi_error)
                })
            })
        }?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out_report_json, owned_c_string(&text), "out_report_json") }
    })
}

/// Creates a scenario run that replays a choice log, for stepping and scrubbing a counterexample: `choice_log_json`
/// is a counterexample object of an exploration report (its `choice_log` is used) or the choice log object itself.
/// Its decisions and draws come from the log, then natural outcomes once it is used up; `run.seed` is not used.
/// Free the handle with `sarita_sim_hybrid_free`.
///
/// Errors: as `sarita_sim_hybrid_create`; `SARITA_STATUS_PARSE` for text that is not a choice log;
/// `SARITA_STATUS_INVALID_ARGUMENT` (detail `kind` `invalid_log`) for another log version. A log that does not
/// belong to the scenario fails when stepped (`SARITA_STATUS_EXECUTION`, detail `kind` `choice`).
///
/// # Safety
/// Both strings null or NUL-terminated; `out` null or valid for writing one pointer.
pub unsafe extern "C" fn sarita_sim_hybrid_create_replay(
    scenario_json: *const c_char,
    choice_log_json: *const c_char,
    out: *mut *mut SaritaSimHybrid,
) -> SaritaStatus {
    ffi_call(|| {
        check_out(out, "out")?;
        // SAFETY: the caller guarantees both are null or NUL-terminated and valid during the call.
        let (scenario, log) = unsafe {
            (
                borrow_str(scenario_json, "scenario_json")?,
                borrow_str(choice_log_json, "choice_log_json")?,
            )
        };
        let document = ScenarioDocument::from_json(scenario).map_err(ffi_error)?;
        let log = choice_log_from_json(log).map_err(ffi_error)?;
        let run = ScenarioRun::replaying(document, log, &ScenarioRegistry::built_in())
            .map_err(ffi_error)?;
        // SAFETY: checked non-null; the caller guarantees it is writable.
        unsafe { write_out(out, new_handle::<SaritaSimHybrid>(run), "out") }
    })
}
