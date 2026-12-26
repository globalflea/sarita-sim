// Copyright (c) 2026 the Sarita project authors

//! The boundary after settle: the stop check, the boundary
//! sample, the keyframe, the end check and the plan of the next horizon.

use super::advance::{Step, micros_of};
use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::handler::HybridRunObserver;
use super::session::{Active, Phase};
use super::trace::HybridLoopTraceRecord;
use crate::choice::ChoiceOracle;
use crate::observation::SimObservationPoint;
use sarita_sim_dynamics::HybridModel;

/// Where a run's horizon would end (Swift's `next`), or that the boundary needs settling again.
enum Boundary {
    Done,
    Settle,
    Horizon(i64),
}

impl HybridSimulation {
    /// After settle: the stop check, the boundary sample, the keyframe and the plan.
    pub(crate) fn boundary_step<E>(
        &mut self,
        a: &mut Active,
        oracle: &mut dyn ChoiceOracle,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Step, HybridError<E>> {
        match self.boundary(a, oracle, observer)? {
            Boundary::Done => Ok(Step::Finished),
            Boundary::Settle => {
                a.phase = Phase::settle();
                Ok(Step::Continue)
            }
            Boundary::Horizon(next) => {
                a.phase = Phase::Integrate { next };
                Ok(Step::Continue)
            }
        }
    }

    fn boundary<E>(
        &mut self,
        a: &mut Active,
        oracle: &mut dyn ChoiceOracle,
        mut observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Boundary, HybridError<E>> {
        let (now, grid) = (a.now, a.session.grid);
        let origin = grid.origin_micros();
        // A stop can leave work due at `now`; the resumed run finishes the instant and samples it then.
        if a.run.stopped && self.work_due(now, &a.model)? {
            self.trace(|| HybridLoopTraceRecord::Sample {
                k: -1,
                stop: false,
                done: true,
            });
            return Ok(Boundary::Done);
        }
        let stopped_before = a.run.stopped;
        let mut sampled = -1;
        if let Some(k) = grid
            .sample_index(now)
            .filter(|&k| k > a.session.last_sample_index)
        {
            self.simulation.observe_sample(&a.model, now, grid)?;
            a.session.last_sample_index = k;
            sampled = k;
            let point = SimObservationPoint::Sample(u64::try_from(k).unwrap_or_default());
            self.notify(observer.as_deref_mut(), point, now, oracle, &mut a.run)?;
        }
        if let Some(j) = a
            .session
            .keyframe_index(now)
            .filter(|&j| j > a.session.last_keyframe_index)
        {
            a.session.last_keyframe_index = j;
            self.capture_with(&a.session, oracle, observer)?;
            a.run.keyframes += 1;
        }
        let done = a.run.stopped || now >= a.end;
        let stop = a.run.stopped && !stopped_before;
        self.trace(|| HybridLoopTraceRecord::Sample {
            k: sampled,
            stop,
            done,
        });
        if done {
            return Ok(Boundary::Done);
        }
        let mut next = a.end;
        if let Some(head) = self.fel.peek() {
            next = next.min(micros_of(head.time)?);
        }
        if let Some(discrete) = self.simulation.next_discrete_update_micros(&a.model)? {
            next = next.min(discrete);
        }
        let unkeyed = next;
        if let Some(keyframe) = a.session.next_keyframe_micros() {
            next = next.min(keyframe);
        }
        self.trace(|| HybridLoopTraceRecord::Plan {
            next: next - origin,
            keyframe: next < unkeyed,
        });
        Ok(if next > now {
            Boundary::Horizon(next)
        } else {
            Boundary::Settle
        })
    }

    /// Whether an event or a discrete update is still due at `micros` (a stop ended settle early).
    pub(crate) fn work_due<E>(
        &self,
        micros: i64,
        model: &HybridModel,
    ) -> Result<bool, HybridError<E>> {
        if let Some(head) = self.fel.peek()
            && micros_of(head.time)? <= micros
        {
            return Ok(true);
        }
        self.discrete_due(micros, model)
    }

    /// Whether a discrete update is due at or before `micros`.
    pub(crate) fn discrete_due<E>(
        &self,
        micros: i64,
        model: &HybridModel,
    ) -> Result<bool, HybridError<E>> {
        Ok(self
            .simulation
            .next_discrete_update_micros(model)?
            .is_some_and(|d| d <= micros))
    }
}
