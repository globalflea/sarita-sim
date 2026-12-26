// Copyright (c) 2026 the Sarita project authors

//! The stochastic bouncing ball of the Swift scrub tests (`StochasticBall` in `HybridScrubTests`, `ChoiceBall` in
//! `ChoiceTestSupport`): restitution and kick delays drawn from the run's generator, adaptive `dp5`, keyframes
//! every 0.5 s; the choice ball also decides each kick's strength through the oracle (`ball.kick.strong`, p 0.7).

use super::{BouncingBall, Event, ms};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, Solver, SystemId};
use sarita_sim::hybrid::{
    HybridContext, HybridHandler, HybridRunRequest, HybridSimulation, STATE_EVENT_TAG,
};
use sarita_sim::{ChoicePoint, FutureEventList, SimEvent, SimulationClock, VirtualTime};

/// The ball's bridge (`KICK` pending at 750 ms) and the ball's id.
pub fn stochastic_ball() -> (HybridSimulation, SystemId) {
    let mut sim = Simulation::new();
    let ball = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(|d| BouncingBall::build(d, 5.0, 9.81)));
    let build = |sim: &mut Simulation| -> Result<(), DynError> {
        sim.model_mut().store(ball, "h")?;
        sim.model_mut().store(ball, "v")?;
        sim.model_mut()
            .leaf_mut(ball)?
            .add_break_smaller("h", 0.0)?;
        sim.model_mut().add_root(ball, Some("ball"))?;
        Ok(())
    };
    build(&mut sim).expect("ball");
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    hybrid
        .fel_mut()
        .schedule(ms(750), 0, SimEvent::tagged("KICK"));
    (hybrid, ball)
}

/// The ball's run request to `until`: 10 ms samples, `dp5`, keyframes every 500 ms.
pub fn ball_request(until: VirtualTime) -> HybridRunRequest {
    HybridRunRequest::new(until, ms(10))
        .with_solver(Solver::dormand_prince5())
        .with_keyframes(ms(500))
}

/// The ball's handlers; `choice`: the choice ball's kick decision.
pub struct BallHandler {
    pub ball: SystemId,
    pub choice: bool,
}

fn choice_error(e: impl ToString) -> DynError {
    DynError::InvalidConfiguration(e.to_string())
}

impl HybridHandler<DynError> for BallHandler {
    fn on_event(&mut self, event: &Event, ctx: &mut HybridContext<'_>) -> Result<(), DynError> {
        match event.payload.tag.as_str() {
            STATE_EVENT_TAG => {
                let e = 0.6 + 0.3 * ctx.oracle().generator().next_f64();
                let d = ctx.simulation_mut().model_mut().leaf_mut(self.ball)?;
                let v = d.states.get_scalar("v")?;
                d.states.set_scalar("v", -e * v)?;
                d.states.set_scalar("h", 0.0)?;
            }
            "KICK" => {
                let kick = if self.choice {
                    let point = ChoicePoint::custom("ball.kick.strong");
                    if ctx.choose_bernoulli(&point, 0.7).map_err(choice_error)? {
                        2.0
                    } else {
                        0.5
                    }
                } else {
                    2.0
                };
                let d = ctx.simulation_mut().model_mut().leaf_mut(self.ball)?;
                let v = d.states.get_scalar("v")?;
                d.states.set_scalar("v", v + kick)?;
                let delay = 300_000 + ctx.oracle().generator().next_u64() % 500_000;
                let delay = VirtualTime::from_micros(delay).map_err(choice_error)?;
                ctx.schedule_tag(delay, "KICK");
            }
            _ => {}
        }
        Ok(())
    }
}
