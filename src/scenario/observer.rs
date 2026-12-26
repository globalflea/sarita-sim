// Copyright (c) 2026 the Sarita project authors

//! What a scenario run lends the bridge as its observer: the bounded observation log the UI drains, and the
//! monitors.

use super::error::ScenarioRunError;
use super::handler::DispatchedEvent;
use super::monitor::ScenarioMonitor;
use crate::hybrid::HybridRunObserver;
use crate::hybrid::sarita_sim_dynamics::Simulation;
use crate::observation::{SimObservation, SimObservationPoint};
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Observations (and dispatched events) kept until drained; the oldest are dropped beyond this.
pub const DEFAULT_LOG_CAPACITY: usize = 65_536;

/// Where an observation was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "point", rename_all = "snake_case")]
pub enum ObservedPoint {
    /// After an event was dispatched.
    Event {
        /// The event's sequence number.
        sequence: u64,
        /// Its tag (empty if the log dropped it).
        tag: String,
        /// Its description.
        description: String,
    },
    /// After the discrete systems due ran.
    Discrete,
    /// At a sample of the grid.
    Sample {
        /// The sample's index on the grid.
        index: u64,
    },
}

/// One drained observation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationRecord {
    /// When, in ns.
    pub time_ns: u64,
    /// Where.
    #[serde(flatten)]
    pub point: ObservedPoint,
    /// The run's choice index (`None`: the oracle does not count).
    pub choice_index: Option<usize>,
}

/// What a drain returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationBatch {
    /// Schema of the batch.
    pub schema: u32,
    /// Observations dropped since the last drain because the log was full.
    pub dropped: u64,
    /// The observations, oldest first.
    pub observations: Vec<ObservationRecord>,
}

/// The bounded log.
#[derive(Clone, Debug)]
pub(crate) struct ObservationLog {
    records: VecDeque<SimObservation>,
    capacity: usize,
    dropped: u64,
}

impl ObservationLog {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            records: VecDeque::new(),
            capacity: capacity.max(1),
            dropped: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    fn push(&mut self, o: &SimObservation) {
        if self.records.len() >= self.capacity {
            self.records.pop_front();
            self.dropped += 1;
        }
        self.records.push_back(o.clone());
    }

    /// Takes everything, joining event observations with the handler's dispatched events by sequence number.
    pub(crate) fn drain(&mut self, events: &mut VecDeque<DispatchedEvent>) -> ObservationBatch {
        let mut out = Vec::with_capacity(self.records.len());
        for o in self.records.drain(..) {
            let point = match o.point {
                SimObservationPoint::Event { sequence } => {
                    while events.front().is_some_and(|e| e.sequence != sequence) {
                        events.pop_front();
                    }
                    let found = events.pop_front();
                    ObservedPoint::Event {
                        sequence,
                        tag: found.as_ref().map(|e| e.tag.clone()).unwrap_or_default(),
                        description: found.map(|e| e.description).unwrap_or_default(),
                    }
                }
                SimObservationPoint::Discrete => ObservedPoint::Discrete,
                SimObservationPoint::Sample(index) => ObservedPoint::Sample { index },
            };
            out.push(ObservationRecord {
                time_ns: o.time.ticks(),
                point,
                choice_index: o.choice_index,
            });
        }
        events.clear();
        let dropped = std::mem::take(&mut self.dropped);
        ObservationBatch {
            schema: super::SCENARIO_SCHEMA,
            dropped,
            observations: out,
        }
    }
}

/// The observer lent to the bridge for one call.
pub(crate) struct ScenarioObserver<'a> {
    pub(crate) log: &'a mut ObservationLog,
    pub(crate) monitors: &'a mut [ScenarioMonitor],
}

impl HybridRunObserver<ScenarioRunError> for ScenarioObserver<'_> {
    fn observe(
        &mut self,
        observation: &SimObservation,
        simulation: &Simulation,
    ) -> Result<bool, ScenarioRunError> {
        self.log.push(observation);
        let mut stop = false;
        for monitor in self.monitors.iter_mut() {
            stop = monitor.observe(observation, simulation)? || stop;
        }
        Ok(stop)
    }

    fn keyframe_captured(&mut self, time: VirtualTime) {
        for monitor in self.monitors.iter_mut() {
            monitor.keyframe_captured(time);
        }
    }

    fn rewound(&mut self, time: VirtualTime) -> Result<(), ScenarioRunError> {
        for monitor in self.monitors.iter_mut() {
            monitor.rewound(time)?;
        }
        Ok(())
    }
}
