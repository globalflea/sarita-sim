// Copyright (c) 2026 the Sarita project authors

//! The interpreter of action lists: [`ScenarioHandler`] implements `HybridHandler` over a document's
//! `on_event`, `on_state_event` and `on_discrete_step`.

use super::action::{Action, NativeCall, ScheduleAction};
use super::error::ScenarioRunError;
use super::expr::Expr;
use super::native::{NativeAction, NativeArgs};
use super::vars::{ModelEnv, write_var};
use crate::choice::ChoicePoint;
use crate::event::{EventId, Scheduled, SimEvent};
use crate::hybrid::{HybridContext, HybridHandler};
use crate::time::VirtualTime;
use std::collections::{BTreeMap, VecDeque};

/// Event information kept for the observation log (bounded like it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DispatchedEvent {
    pub(crate) sequence: u64,
    pub(crate) tag: String,
    pub(crate) description: String,
}

/// The handlers of a scenario, as data.
#[derive(Clone, Debug)]
pub struct ScenarioHandler {
    on_event: BTreeMap<String, Vec<Action>>,
    on_state_event: Vec<(String, Vec<Action>)>,
    on_discrete_step: Vec<Action>,
    natives: BTreeMap<String, NativeAction>,
    pub(crate) dispatched: VecDeque<DispatchedEvent>,
    pub(crate) capacity: usize,
}

impl ScenarioHandler {
    /// Handlers running `on_event[tag]` for each event, the rule whose source (`"<path>.<variable>"`) names a state
    /// event, and `on_discrete_step` after each discrete step.
    #[must_use]
    pub fn new(
        on_event: BTreeMap<String, Vec<Action>>,
        on_state_event: Vec<(String, Vec<Action>)>,
        on_discrete_step: Vec<Action>,
    ) -> Self {
        Self {
            on_event,
            on_state_event,
            on_discrete_step,
            natives: BTreeMap::new(),
            dispatched: VecDeque::new(),
            capacity: super::observer::DEFAULT_LOG_CAPACITY,
        }
    }

    /// The same handlers, with these native actions callable (`{"native": ...}`). An
    /// action naming one that is not here fails the run.
    #[must_use]
    pub fn with_natives(mut self, natives: BTreeMap<String, NativeAction>) -> Self {
        self.natives = natives;
        self
    }

    fn remember(&mut self, event: &Scheduled<SimEvent>) {
        if self.dispatched.len() >= self.capacity {
            self.dispatched.pop_front();
        }
        self.dispatched.push_back(DispatchedEvent {
            sequence: event.sequence,
            tag: event.payload.tag.clone(),
            description: event.payload.description.clone(),
        });
    }
}

/// What an action list runs with besides the context: the dispatched event, the native actions, and the ids of
/// events this list scheduled, by tag (for `cancel`).
struct Scope<'a> {
    event: Option<&'a SimEvent>,
    natives: &'a BTreeMap<String, NativeAction>,
    scheduled: Vec<(String, EventId)>,
}

fn native(
    call: &NativeCall,
    ctx: &mut HybridContext<'_>,
    scope: &Scope<'_>,
) -> Result<(), ScenarioRunError> {
    let action = scope
        .natives
        .get(&call.name)
        .ok_or_else(|| ScenarioRunError::Native {
            name: call.name.clone(),
            message: "not registered".to_string(),
        })?;
    let mut values = Vec::with_capacity(call.args.len());
    for a in &call.args {
        values.push(eval(a, ctx, scope.event)?);
    }
    let args = NativeArgs {
        values: &values,
        text: call.text.as_deref(),
        event: scope.event,
    };
    action(ctx, &args)
}

/// Runs `actions` in order on `ctx` within `scope`.
fn run_actions(
    actions: &[Action],
    ctx: &mut HybridContext<'_>,
    scope: &mut Scope<'_>,
) -> Result<(), ScenarioRunError> {
    let event = scope.event;
    for action in actions {
        match action {
            Action::Set(set) => {
                let value = eval(&set.value, ctx, event)?;
                write_var(ctx.simulation_mut().model_mut(), &set.target, value)?;
            }
            Action::Schedule(s) => schedule(s, ctx, event, &mut scope.scheduled)?,
            Action::Cancel(c) => {
                let pending: Vec<EventId> = ctx
                    .fel()
                    .iter()
                    .filter(|e| e.payload.tag == c.tag)
                    .map(|e| e.id)
                    .collect();
                for id in pending {
                    ctx.cancel(id);
                }
                for (tag, id) in &scope.scheduled {
                    if *tag == c.tag {
                        ctx.cancel(*id);
                    }
                }
            }
            Action::Bernoulli(b) => {
                let p = eval(&b.p, ctx, event)?;
                let yes = ctx.choose_bernoulli(&ChoicePoint::custom(b.site.as_str()), p)?;
                let branch = if yes { &b.then } else { &b.otherwise };
                run_actions(branch, ctx, scope)?;
            }
            Action::Uniform(u) => {
                let n = u.branches.len();
                let draw = ctx.oracle().generator().next_f64();
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss
                )]
                let natural = ((draw * n as f64) as usize).min(n.saturating_sub(1));
                let point = ChoicePoint::custom_with_arity(u.site.as_str(), n);
                let k = ctx.choose(&point, natural)?;
                if let Some(branch) = u.branches.get(k) {
                    run_actions(branch, ctx, scope)?;
                }
            }
            Action::Stop => ctx.stop(),
            Action::Native(call) => native(call, ctx, scope)?,
        }
    }
    Ok(())
}

fn eval(
    expr: &Expr,
    ctx: &HybridContext<'_>,
    event: Option<&SimEvent>,
) -> Result<f64, ScenarioRunError> {
    let env = ModelEnv {
        simulation: ctx.simulation(),
        event,
    };
    Ok(expr.eval(&env)?)
}

fn schedule(
    s: &ScheduleAction,
    ctx: &mut HybridContext<'_>,
    event: Option<&SimEvent>,
    scheduled: &mut Vec<(String, EventId)>,
) -> Result<(), ScenarioRunError> {
    let delay = match (&s.delay_us, &s.delay_s) {
        (Some(us), _) => VirtualTime::from_micros(*us)?,
        (None, Some(seconds)) => VirtualTime::from_secs_f64(eval(seconds, ctx, event)?)?,
        (None, None) => VirtualTime::ZERO,
    };
    let payload = match (&s.values, &s.description) {
        (Some(values), _) => {
            let mut out = Vec::with_capacity(values.len());
            for v in values {
                out.push(eval(v, ctx, event)?);
            }
            SimEvent::with_values(s.tag.as_str(), &out)
        }
        (None, Some(description)) => SimEvent::new(s.tag.as_str(), description.as_str()),
        (None, None) => SimEvent::tagged(s.tag.as_str()),
    };
    let id = ctx.schedule(delay, s.priority, payload);
    scheduled.push((s.tag.clone(), id));
    Ok(())
}

impl ScenarioHandler {
    fn scope<'a>(&'a self, event: Option<&'a SimEvent>) -> Scope<'a> {
        Scope {
            event,
            natives: &self.natives,
            scheduled: Vec::new(),
        }
    }
}

impl HybridHandler<ScenarioRunError> for ScenarioHandler {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), ScenarioRunError> {
        self.remember(event);
        if let Some(actions) = self.on_event.get(&event.payload.tag) {
            run_actions(actions, ctx, &mut self.scope(Some(&event.payload)))?;
        }
        Ok(())
    }

    fn on_state_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), ScenarioRunError> {
        self.remember(event);
        let rule = self
            .on_state_event
            .iter()
            .find(|(source, _)| *source == event.payload.description);
        if let Some((_, actions)) = rule {
            run_actions(actions, ctx, &mut self.scope(Some(&event.payload)))?;
        }
        Ok(())
    }

    fn on_discrete_step(&mut self, ctx: &mut HybridContext<'_>) -> Result<(), ScenarioRunError> {
        run_actions(&self.on_discrete_step, ctx, &mut self.scope(None))
    }
}
