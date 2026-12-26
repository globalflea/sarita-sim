// Copyright (c) 2026 the Sarita project authors

//! The C interface of Sarita Sim (feature `ffi`):
//! a scenario run ([`crate::scenario::ScenarioRun`]) behind the opaque handle
//! `SaritaSimHybrid`, on `sarita_core::ffi`'s helpers (status codes, per-thread error slot, panic barrier,
//! typed handles with an in-use flag and poisoning, owned strings and buffers).
//!
//! Every function here is `pub unsafe extern "C" fn` **without** `#[no_mangle]`: the umbrella crate
//! `sarita-ffi` exports each exactly once through a forwarding wrapper. Calls are synchronous and never
//! call back; structured values cross as JSON with `"schema": 1`, series as `SaritaBuffer`s, times as
//! `uint64_t` ns. This module is the only place in the crate with `unsafe`.
//!
//! Exploration (`sarita_sim_explore`) is one blocking call taking a `SaritaCancelToken` (core) and a
//! `SaritaSimExploreProgress`: shared handles another thread may use while the call runs.
//! `sarita_sim_hybrid_create_replay` turns a counterexample into a run to step and scrub.

mod explore;
mod hybrid;
mod query;

pub use explore::{
    ExploreProgress, SaritaSimExploreProgress, sarita_sim_explore,
    sarita_sim_explore_progress_free, sarita_sim_explore_progress_get,
    sarita_sim_explore_progress_new, sarita_sim_hybrid_create_replay,
};
pub use hybrid::{
    sarita_sim_hybrid_create, sarita_sim_hybrid_drain_observations_json, sarita_sim_hybrid_free,
    sarita_sim_hybrid_set_paused, sarita_sim_hybrid_step, sarita_sim_hybrid_step_until,
    sarita_sim_hybrid_summary_json, sarita_sim_hybrid_time,
};
pub use query::{
    sarita_sim_hybrid_capture_keyframe, sarita_sim_hybrid_keyframe_times,
    sarita_sim_hybrid_monitor_add, sarita_sim_hybrid_monitor_status_json, sarita_sim_hybrid_scrub,
    sarita_sim_hybrid_series, sarita_sim_hybrid_series_times,
};

use crate::scenario::{RunOutcome, ScenarioError, ScenarioRun};
use sarita_core::ffi::{FfiError, HandleKind, SaritaStatus};

/// Opaque handle to a scenario run on the hybrid bridge. Created with `sarita_sim_hybrid_create`, freed with
/// `sarita_sim_hybrid_free`. One caller at a time (a second concurrent caller gets `SARITA_STATUS_HANDLE_BUSY`);
/// after a panic inside a call the handle is poisoned and only `free` works.
pub struct SaritaSimHybrid {
    _private: [u8; 0],
}

impl HandleKind for SaritaSimHybrid {
    type Value = ScenarioRun;
    const TAG: u32 = 0x0003_0001;
    const NAME: &'static str = "SaritaSimHybrid";
}

/// How a `step` or `scrub` call ended.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaritaSimRunStatus {
    /// The run reached its end (a scrub: its target).
    Finished = 0,
    /// The step budget is spent: call again (a scrub: with the same target).
    Suspended = 1,
    /// The clock is paused where the bridge must move it: resume it and call again.
    Paused = 2,
    /// A `stop` action ended the run early; `step` resumes it.
    Stopped = 3,
    /// A monitor with `stop_on_violation` ended the run early; `step` resumes it.
    StoppedByMonitor = 4,
}

impl From<RunOutcome> for SaritaSimRunStatus {
    fn from(outcome: RunOutcome) -> Self {
        match outcome {
            RunOutcome::Finished => Self::Finished,
            RunOutcome::Suspended => Self::Suspended,
            RunOutcome::Paused => Self::Paused,
            RunOutcome::Stopped => Self::Stopped,
            RunOutcome::StoppedByMonitor => Self::StoppedByMonitor,
        }
    }
}

/// A scenario error as a status, message and JSON detail (`kind`, and `path`, `line`, `column` where known).
pub(crate) fn ffi_error(error: ScenarioError) -> FfiError {
    let kind = error.kind();
    let message = error.to_string();
    let (code, detail) = match &error {
        ScenarioError::Parse {
            path, line, column, ..
        } => (
            SaritaStatus::Parse,
            serde_json::json!({ "kind": kind, "path": path, "line": line, "column": column }),
        ),
        ScenarioError::Invalid { path, .. } => (
            SaritaStatus::InvalidArgument,
            serde_json::json!({ "kind": kind, "path": path }),
        ),
        ScenarioError::NotFound(_) => (SaritaStatus::NotFound, serde_json::json!({ "kind": kind })),
        ScenarioError::Explore { .. } => {
            let code = match kind {
                "invalid_options" | "invalid_log" => SaritaStatus::InvalidArgument,
                _ => SaritaStatus::Execution,
            };
            (code, serde_json::json!({ "kind": kind }))
        }
        ScenarioError::Run(_) => {
            let code = match kind {
                "no_preceding_keyframe" => SaritaStatus::NotFound,
                "not_whole_micros" | "invalid_interval" => SaritaStatus::InvalidArgument,
                _ => SaritaStatus::Execution,
            };
            (code, serde_json::json!({ "kind": kind }))
        }
    };
    FfiError::new(code, message).with_detail(detail)
}

/// A JSON serialisation failure (not expected for these plain types) as an error.
pub(crate) fn json_error(e: &serde_json::Error) -> FfiError {
    FfiError::new(SaritaStatus::Execution, format!("writing JSON: {e}"))
}

/// A step budget from C: 0 is unlimited.
pub(crate) fn budget(max_steps: u64) -> Option<u64> {
    (max_steps > 0).then_some(max_steps)
}
