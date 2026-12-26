// Copyright (c) 2026 the Sarita project authors

//! Checking temporal properties of a recorded trace, three-valued: satisfied, violated, or not yet decidable;
//! offline over a whole trace ([`TraceEvaluator`]) or online, one observation at a time ([`TraceMonitor`]).

mod devs_monitor;
mod evaluator;
mod explain;
mod formula;
#[cfg(feature = "hybrid")]
mod hybrid_monitor;
mod monitor;
mod monitor_decide;
mod property;
mod robustness;
mod sliding;
mod step;
mod verdict;
mod witness_state;

pub use devs_monitor::{DevsMonitorError, DevsTraceMonitor, TraceMonitorStop};
pub use evaluator::{TraceError, TraceEvaluator};
pub use formula::TemporalFormula;
#[cfg(feature = "hybrid")]
pub use hybrid_monitor::{HybridMonitorError, HybridProjection, HybridTraceMonitor};
pub use monitor::{MonitorReport, MonitorState, TraceMonitor, TraceMonitorError};
pub use property::SimProperty;
pub use robustness::RobustnessInterval;
pub use sliding::SlidingWindow;
pub use step::{MonitorStep, SimStep, SolverErrorModel, StepProperty, Tolerance};
pub use verdict::{Scope, TraceSample, Verdict, Witness};
