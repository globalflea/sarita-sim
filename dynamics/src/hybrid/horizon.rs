// Copyright (c) 2026 the Sarita project authors

//! A horizon `(start, end]` of a hybrid run, integrated segment by segment between grid points: every solver lands on
//! each grid point inside the
//! horizon and observes it there (`post_step`, stores); the end is synchronised, not observed, since the bridge
//! observes it after its events. Swift's loop is split at its `onSample` call and between steps so that it can
//! return and be resumed; the arithmetic and the order of model calls are Swift's.

use super::segment::{Budget, Segment, Span, integrate_segment};
use super::{Horizon, HorizonLimits, HorizonStatus, HybridGrid, HybridModel, HybridStepper, StateCrossing};
use crate::error::DynError;
use crate::ode::same_values;
use crate::sim::Simulation;

impl Simulation {
    /// Starts the horizon `(start_micros, end_micros]` from the current states (Swift: the first lines of
    /// `integrateHybridHorizon`). An end before the start or before the simulation's current time is
    /// [`DynError::HorizonInPast`]; an end equal to the start is a horizon of zero length (it only synchronises).
    pub fn begin_horizon(
        &mut self,
        m: &HybridModel,
        start_micros: i64,
        end_micros: i64,
        grid: HybridGrid,
    ) -> Result<Horizon, DynError> {
        if end_micros < start_micros || grid.seconds(end_micros) < self.time {
            return Err(DynError::HorizonInPast {
                start_micros,
                end_micros,
                now_seconds: self.time,
            });
        }
        let mut x = Vec::new();
        self.pack_hybrid(m, &mut x)?;
        let mut levels = Vec::new();
        Self::read_levels(&self.model, &m.leaves, &mut levels)?;
        Ok(Horizon {
            end_micros,
            grid,
            segment_start: start_micros,
            k: grid.first_sample_after(start_micros)?,
            x,
            levels,
            cached_k1: Vec::new(),
            has_cached_k1: false,
            t: None,
            paused_at: None,
            done: false,
            resync_clipped: true,
        })
    }

    /// Integrates `h` until its end, a watcher crossing, an inner sample (with `limits.pause_at_samples`) or the
    /// step budget (`limits.max_steps`), and says which. `stepper` carries the adapted step size and
    /// `last_sample_index` the last observed grid index, as Swift's `inout` arguments. Calling it again on the
    /// same `h` continues where it stopped; on a finished horizon it is an error.
    pub fn advance_horizon(
        &mut self,
        m: &HybridModel,
        h: &mut Horizon,
        stepper: &mut HybridStepper,
        last_sample_index: &mut i64,
        limits: HorizonLimits,
    ) -> Result<HorizonStatus, DynError> {
        if h.done {
            return Err(DynError::InvalidConfiguration("The horizon has ended".to_string()));
        }
        h.paused_at = None;
        let mut budget = Budget(limits.max_steps);
        let grid = h.grid;
        while h.segment_start < h.end_micros {
            let sample = grid.micros_of_sample(h.k)?;
            let segment_end = sample.min(h.end_micros);
            let full = segment_end == sample && grid.sample_index(h.segment_start) == h.k.checked_sub(1);
            let t0 = grid.seconds(h.segment_start);
            let t1 = grid.seconds(segment_end);
            let rk4_step = if full { grid.interval_seconds() } else { t1 - t0 };
            let span = Span { t0, t1, rk4_step };
            let (mut p, w) = self.hybrid_parts(m);
            match integrate_segment(&mut p, w, h, &m.leaves, span, stepper, &mut budget)? {
                Segment::Finished => {}
                Segment::Crossing(c) => {
                    h.done = true;
                    return Ok(HorizonStatus::Crossing(c));
                }
                Segment::Suspended(seconds) => return Ok(HorizonStatus::Suspended { seconds }),
            }
            if segment_end == sample {
                let k = h.k;
                h.k += 1;
                if segment_end < h.end_micros {
                    self.observe_inner_sample(m, h, t1)?;
                    *last_sample_index = k;
                    h.segment_start = segment_end;
                    if limits.pause_at_samples {
                        h.paused_at = Some((sample, t1));
                        return Ok(HorizonStatus::Sampled { micros: sample, k });
                    }
                    continue;
                }
            }
            h.segment_start = segment_end;
        }
        let t_end = grid.seconds(h.end_micros);
        let (mut p, _) = self.hybrid_parts(m);
        p.sync(&h.x, t_end)?;
        self.time = t_end;
        h.done = true;
        Ok(HorizonStatus::Reached { micros: h.end_micros })
    }

    /// Observe the inner sample, drop the FSAL stage if the observation changed the model or `x`,
    /// read the levels again.
    fn observe_inner_sample(&mut self, m: &HybridModel, h: &mut Horizon, t1: f64) -> Result<(), DynError> {
        let (mut p, w) = self.hybrid_parts(m);
        w.before.clone_from(&h.x);
        let rewrites = p.sync_post_step;
        let changed = p.observe_values(&mut h.x, t1)?;
        if changed || (rewrites && !same_values(&h.x, &w.before)) {
            h.has_cached_k1 = false;
        }
        Self::read_levels(p.model, &m.leaves, &mut h.levels)
    }

    /// Ends `h` at the sample it paused at: the model synchronised there and the time set to it.
    /// Returns the sample's µs; an error unless `h` paused at a sample.
    pub fn stop_horizon_at_sample(&mut self, m: &HybridModel, h: &mut Horizon) -> Result<i64, DynError> {
        let Some((micros, t1)) = h.paused_at.filter(|_| !h.done) else {
            return Err(DynError::InvalidConfiguration(
                "The horizon did not pause at a sample".to_string(),
            ));
        };
        let (mut p, _) = self.hybrid_parts(m);
        p.sync(&h.x, t1)?;
        self.time = t1;
        h.done = true;
        h.paused_at = None;
        Ok(micros)
    }

    /// Swift's `integrateHybridHorizon` without an `onSample` stop: the whole horizon in one call; the crossing
    /// that ended it early, or `None` when it reached `end_micros`.
    pub fn integrate_hybrid_horizon(
        &mut self,
        m: &HybridModel,
        start_micros: i64,
        end_micros: i64,
        grid: HybridGrid,
        stepper: &mut HybridStepper,
        last_sample_index: &mut i64,
    ) -> Result<Option<StateCrossing>, DynError> {
        let mut h = self.begin_horizon(m, start_micros, end_micros, grid)?;
        match self.advance_horizon(m, &mut h, stepper, last_sample_index, HorizonLimits::default())? {
            HorizonStatus::Crossing(c) => Ok(Some(c)),
            _ => Ok(None),
        }
    }
}
