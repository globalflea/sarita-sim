// Copyright (c) 2026 the Sarita project authors

//! The horizon `(now, next]` (Swift `advanceLoop`'s `integrateHybridHorizon` call and what follows): wait for a running
//! clock, integrate with the observer asked at every inner
//! sample, schedule a crossing as a state event, record the horizon, move the clock.

use super::advance::{Budget, Step, time_of};
use super::bridge::HybridSimulation;
use super::error::HybridError;
use super::handler::HybridRunObserver;
use super::session::{Active, Phase};
use super::trace::HybridLoopTraceRecord;
use super::{STATE_EVENT_PRIORITY, STATE_EVENT_TAG};
use crate::choice::ChoiceOracle;
use crate::event::SimEvent;
use crate::observation::SimObservationPoint;
use sarita_sim_dynamics::{HorizonLimits, HorizonStatus};

/// How a horizon ended.
struct Ended {
    next: i64,
    crossing: bool,
    observer: bool,
}

impl HybridSimulation {
    /// One step of the horizon phases: start it, integrate it (until it ends, a sample or the budget), or move
    /// the clock to its end.
    pub(crate) fn horizon_step<E>(
        &mut self,
        a: &mut Active,
        budget: &mut Budget,
        oracle: &mut dyn ChoiceOracle,
        observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Step, HybridError<E>> {
        match &a.phase {
            Phase::Integrate { next } => {
                if !a.run.replaying && self.clock.is_paused() {
                    return Ok(Step::Paused); // Swift: `await clock.waitUntilRunning()` before integrating
                }
                let horizon =
                    self.simulation
                        .begin_horizon(&a.model, a.now, *next, a.session.grid)?;
                a.phase = Phase::Horizon {
                    horizon: Box::new(horizon),
                    samples: Vec::new(),
                };
                Ok(Step::Continue)
            }
            Phase::Horizon { .. } => self.integrate(a, budget, oracle, observer),
            Phase::AdvanceClock { next } => {
                let next = *next;
                if !self.advance_clock(a.now, next, a.run.replaying)? {
                    return Ok(Step::Paused);
                }
                a.now = next;
                a.phase = Phase::settle();
                Ok(Step::Continue)
            }
            Phase::Settle { .. } | Phase::Boundary => Ok(Step::Continue),
        }
    }

    fn integrate<E>(
        &mut self,
        a: &mut Active,
        budget: &mut Budget,
        oracle: &mut dyn ChoiceOracle,
        mut observer: Option<&mut (dyn HybridRunObserver<E> + '_)>,
    ) -> Result<Step, HybridError<E>> {
        let Phase::Horizon { horizon, samples } = &mut a.phase else {
            return Ok(Step::Continue);
        };
        let limits = HorizonLimits {
            pause_at_samples: true,
            // With a budget, one step attempt per call, so each attempt is counted.
            max_steps: budget.0.map(|_| 1),
        };
        let ended = loop {
            if !budget.take() {
                return Ok(Step::Suspend);
            }
            let status = self.simulation.advance_horizon(
                &a.model,
                horizon,
                &mut a.session.stepper,
                &mut a.session.last_sample_index,
                limits,
            )?;
            match status {
                HorizonStatus::Suspended { .. } => {}
                HorizonStatus::Sampled { micros, k } => {
                    samples.push(k);
                    let point = SimObservationPoint::Sample(u64::try_from(k).unwrap_or_default());
                    if self.observe(observer.as_deref_mut(), point, micros, oracle)? {
                        let next = self.simulation.stop_horizon_at_sample(&a.model, horizon)?;
                        a.run.stopped = true;
                        a.run.stopped_by_observer = true;
                        break Ended {
                            next,
                            crossing: false,
                            observer: true,
                        };
                    }
                }
                HorizonStatus::Reached { micros } => {
                    break Ended {
                        next: micros,
                        crossing: false,
                        observer: false,
                    };
                }
                HorizonStatus::Crossing(c) => {
                    let event =
                        SimEvent::new(STATE_EVENT_TAG, format!("{}.{}", c.system_path, c.variable));
                    self.fel
                        .schedule(time_of(c.micros)?, STATE_EVENT_PRIORITY, event);
                    a.run.state_events += 1;
                    break Ended {
                        next: c.micros,
                        crossing: true,
                        observer: false,
                    };
                }
            }
        };
        let samples = std::mem::take(samples);
        if self.loop_trace.is_some() {
            let origin = a.session.grid.origin_micros();
            self.trace(|| HybridLoopTraceRecord::Integrate {
                stop: ended.next - origin,
                crossing: ended.crossing,
                observer: ended.observer,
                samples,
            });
        }
        a.phase = Phase::AdvanceClock { next: ended.next };
        Ok(Step::Continue)
    }
}
