// Copyright (c) 2026 the Sarita project authors

//! Observers of the hybrid tests (Swift `SampleStopper`, `RampThresholdStop`) and a recording one.

use super::state;
use sarita_sim::hybrid::HybridRunObserver;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, Simulation, SystemId};
use sarita_sim::{SimObservation, SimObservationPoint, VirtualTime};
use std::collections::BTreeSet;

/// Asks to stop at the samples in `stop_at`, once each (Swift `SampleStopper`).
pub struct SampleStopper {
    pub stop_at: BTreeSet<u64>,
}

impl HybridRunObserver<DynError> for SampleStopper {
    fn observe(&mut self, o: &SimObservation, _sim: &Simulation) -> Result<bool, DynError> {
        match o.point {
            SimObservationPoint::Sample(k) => Ok(self.stop_at.remove(&k)),
            _ => Ok(false),
        }
    }
}

/// Stops at the first sample where the ramp's `x` reached `threshold`, once (Swift `RampThresholdStop`).
pub struct RampThresholdStop {
    pub ramp: SystemId,
    pub threshold: f64,
    pub stopped_at: Option<u64>,
}

impl HybridRunObserver<DynError> for RampThresholdStop {
    fn observe(&mut self, o: &SimObservation, sim: &Simulation) -> Result<bool, DynError> {
        let SimObservationPoint::Sample(k) = o.point else {
            return Ok(false);
        };
        if self.stopped_at.is_some() || state(sim, self.ramp, "x") < self.threshold {
            return Ok(false);
        }
        self.stopped_at = Some(k);
        Ok(true)
    }
}

/// Records every observation (point, time, choice index).
#[derive(Default)]
pub struct Recorder {
    pub seen: Vec<SimObservation>,
    pub keyframes: Vec<VirtualTime>,
    pub rewinds: Vec<VirtualTime>,
}

impl HybridRunObserver<DynError> for Recorder {
    fn observe(&mut self, o: &SimObservation, _sim: &Simulation) -> Result<bool, DynError> {
        self.seen.push(o.clone());
        Ok(false)
    }

    fn keyframe_captured(&mut self, time: VirtualTime) {
        self.keyframes.push(time);
    }

    fn rewound(&mut self, time: VirtualTime) -> Result<(), DynError> {
        self.rewinds.push(time);
        Ok(())
    }
}
