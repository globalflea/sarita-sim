// Copyright (c) 2026 the Sarita project authors

//! Errors of scenario documents ([`ScenarioError`], each naming the JSON path at fault) and of scenario runs
//! ([`ScenarioRunError`], the fixed error type `E` of the bridge's handlers and observer).

use super::expr::EvalError;
use crate::choice::ChoiceError;
use crate::error::SimError;
use crate::hybrid::HybridError;
use crate::verification::{TraceError, TraceMonitorError};
use sarita_sim_dynamics::DynError;
use thiserror::Error;

/// What went wrong while a scenario ran: the error type the interpreter gives the bridge.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ScenarioRunError {
    /// An expression could not be evaluated, or a variable not written.
    #[error("expression: {0}")]
    Eval(#[from] EvalError),
    /// The model refused an operation.
    #[error("dynamics: {0}")]
    Dynamics(String),
    /// The oracle failed.
    #[error(transparent)]
    Choice(#[from] ChoiceError),
    /// A delay was not a valid time.
    #[error(transparent)]
    Time(#[from] SimError),
    /// A monitor could not rewind or was misconfigured.
    #[error(transparent)]
    Monitor(#[from] TraceMonitorError),
    /// A monitor saw time go back.
    #[error(transparent)]
    Trace(#[from] TraceError),
    /// A native action (a named Rust function that the document calls) failed.
    #[error("native action {name}: {message}")]
    Native {
        /// The action's name.
        name: String,
        /// What went wrong.
        message: String,
    },
}

impl From<DynError> for ScenarioRunError {
    fn from(error: DynError) -> Self {
        Self::Dynamics(error.to_string())
    }
}

/// Why a scenario document was refused or a scenario call failed.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ScenarioError {
    /// The text is not JSON of the document's shape.
    #[error("{path}: {message} (line {line}, column {column})")]
    Parse {
        /// The JSON path where reading stopped (`run.until_us`, `on_event.KICK[0]`).
        path: String,
        /// Line of the error, from 1.
        line: usize,
        /// Column of the error, from 1.
        column: usize,
        /// What the reader expected.
        message: String,
    },
    /// The document parsed but is not valid.
    #[error("{path}: {message} ({kind})")]
    Invalid {
        /// The JSON path at fault.
        path: String,
        /// A stable snake-case name of the problem (`unknown_variable`, `duplicate_watch`, …).
        kind: &'static str,
        /// What is wrong.
        message: String,
    },
    /// A name asked for (a system, a stored variable) does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// The bridge failed.
    #[error("run: {0}")]
    Run(#[from] HybridError<ScenarioRunError>),
    /// An exploration failed: invalid options, a scenario that is not deterministic, a log that cannot be replayed.
    #[error("exploration: {message} ({kind})")]
    Explore {
        /// A stable snake-case name (`invalid_options`, `nondeterministic`, `choice`, `scenario`, `replay_mismatch`,
        /// `invalid_counterexample`, `invalid_log`).
        kind: &'static str,
        /// What went wrong.
        message: String,
    },
}

impl ScenarioError {
    /// An [`ScenarioError::Invalid`].
    pub fn invalid(
        path: impl Into<String>,
        kind: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self::Invalid {
            path: path.into(),
            kind,
            message: message.into(),
        }
    }

    /// The JSON path at fault, if the error has one.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Parse { path, .. } | Self::Invalid { path, .. } => Some(path),
            _ => None,
        }
    }

    /// A stable snake-case name of the error (the `kind` of an invalid document, else the variant).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Parse { .. } => "parse",
            Self::Invalid { kind, .. } | Self::Explore { kind, .. } => kind,
            Self::NotFound(_) => "not_found",
            Self::Run(e) => run_kind(e),
        }
    }
}

/// The snake-case name of a bridge error.
#[must_use]
pub fn run_kind(error: &HybridError<ScenarioRunError>) -> &'static str {
    match error {
        HybridError::InvalidInterval(_) => "invalid_interval",
        HybridError::NotWholeMicros(_) => "not_whole_micros",
        HybridError::EndBeforeStart { .. } => "end_before_start",
        HybridError::EventInPast { .. } => "event_in_past",
        HybridError::ClockDesync { .. } => "clock_desync",
        HybridError::ZenoLimit { .. } => "zeno_limit",
        HybridError::AlreadyRunning => "already_running",
        HybridError::NoRun => "no_run",
        HybridError::KeyframeWithoutModelState { .. } => "keyframe_without_model_state",
        HybridError::Time(_) => "time",
        HybridError::Dynamics(_) => "dynamics",
        HybridError::Choice(_) => "choice",
        HybridError::Scrub(crate::checkpoint::ScrubError::NoPrecedingKeyframe { .. }) => {
            "no_preceding_keyframe"
        }
        HybridError::Scrub(_) => "scrub",
        HybridError::Handler(_) => "handler",
        HybridError::Observer(_) => "observer",
    }
}
