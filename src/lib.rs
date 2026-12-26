// Copyright (c) 2026 the Sarita project authors

//! # Sarita Sim
//!
//! Deterministic Discrete Event Simulation (DEVS) & Virtual Mesh Kernel in Rust 2024.
//!
//! Enforces zero wall-clock leakage, strict bit-level determinism, and high-performance
//! memory-efficient event scheduling.

#![deny(unsafe_code)]

pub mod checkpoint;
pub mod choice;
pub mod choice_log;
pub mod choice_replay;
pub mod clock;
pub mod error;
pub mod event;
pub mod exact;
pub mod explorer;
pub mod fel;
#[cfg(feature = "ffi")]
#[allow(unsafe_code)] // the C interface: the only module with `unsafe`
pub mod ffi;
#[cfg(feature = "hybrid")]
pub mod hybrid;
pub mod law;
pub mod mesh;
pub mod observation;
#[cfg(feature = "pacer")]
pub mod pacer;
pub mod packet;
pub mod queueing;
#[cfg(feature = "scenario")]
pub mod scenario;
pub mod scheduler;
pub mod time;
pub mod verification;

pub use checkpoint::{
    CaptureExtras, CheckpointError, CheckpointStore, KeyframeId, KeyframeParts, NoHybridState,
    ReplayContext, ReplayError, ScrubError, ScrubResult, ScrubTargets, SimulationKeyframe,
    TimelineScrubber, TimelineScrubberObserver,
};
pub use choice::{ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint, is_bernoulli_choice};
pub use choice_log::{ChoiceEntry, ChoiceLog, RecordingOracle, RngSnapshot};
pub use choice_replay::{ForcingOracle, ReplayOracle};
pub use clock::{ClockSnapshot, SimulationClock, SimulationClockMode};
pub use error::SimError;
pub use event::{EventId, Scheduled, SimEvent};
pub use explorer::{
    Counterexample, Deviation, DevsExplorationModel, DevsModel, DevsScenario,
    ExplorationProperties, ExplorationReport, ExplorationStrategy, ExploredChoice, ExplorerError,
    ExploringOracle, Failure, KernelScenarioError, KeyedOutcomes, Minimised, MonitoredRun,
    Progress, Replayed, Scenario, ScenarioRun, ScenarioViolation, ScheduleExplorer, StopReason,
};
pub use fel::{FutureEventList, FutureEventListSnapshot, tie_break_site};
pub use law::{
    LawState, SampleError, ScalarLaw, draw_law_variates, duration_from_seconds, with_variates,
};
pub use mesh::{LinkProperties, Routing, Undelivered, VirtualMesh};
pub use observation::{SimObservation, SimObservationPoint};
pub use packet::{PacketIds, ScheduledDelivery, SimulatedPacket, Transmission};
pub use queueing::{
    ActiveLease, DEFAULT_LITTLES_LAW_TOLERANCE, QueuedRequest, QueuingMetrics, RequesterId,
    ResourceError, ResourceSnapshot, SimulationResource,
};
pub use sarita_core::algorithms::Xoshiro256StarStar;
pub use sarita_core::collections::{PriorityQueue, RingBuffer};
pub use sarita_core::storage::{WALFormat, WALRecord, WALSyncPolicy};
#[cfg(feature = "wal")]
pub use sarita_core::storage::{WALReader, WALWriter};
pub use scheduler::{TimeSource, inject_now, step_next};
pub use time::VirtualTime;
