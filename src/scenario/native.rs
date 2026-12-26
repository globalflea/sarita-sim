// Copyright (c) 2026 the Sarita project authors

//! The escape hatch for behaviour that data cannot express: a [`ScenarioRegistry`] of named Rust behaviours compiled
//! into the library, registered from Rust before a run is created. Two tables: the dynamics [`Registry`] (native
//! leaf system types, used by the document's `model`) and native actions, plain `fn` pointers (no closures, no
//! state), called by the action `{"native": {"name": N, "args": [EXPR], "text": S}}`.
//!
//! Not reachable from C by design: the C interface never calls back into its caller, so C cannot register a
//! behaviour; a document given through C sees [`ScenarioRegistry::built_in`] only, whose one native action is
//! [`RANDOM_DELAY`].

use super::error::ScenarioRunError;
use crate::event::SimEvent;
use crate::hybrid::HybridContext;
use crate::time::VirtualTime;
use sarita_sim_dynamics::{Registry, registry::Constructor};
use std::collections::BTreeMap;

/// What a native action is given: the values of its `args` (evaluated in order), its `text`, and the dispatched event
/// (`None` in `on_discrete_step`).
#[derive(Clone, Copy, Debug)]
pub struct NativeArgs<'a> {
    /// The evaluated `args`.
    pub values: &'a [f64],
    /// The action's `text` (a tag, a name: whatever the action documents).
    pub text: Option<&'a str>,
    /// The event being dispatched.
    pub event: Option<&'a SimEvent>,
}

/// A native action: a plain function. It must take every decision and draw from `ctx`'s oracle, and keep no state
/// of its own (determinism, scrubbing and exploration rely on both).
pub type NativeAction = fn(&mut HybridContext<'_>, &NativeArgs<'_>) -> Result<(), ScenarioRunError>;

/// Name of the built-in example: schedules the event tagged `text` after a delay drawn uniformly from whole µs in
/// `0..=args[0]` as `next_u64 % (args[0] + 1)` (one draw always), which data cannot express
/// (the scrub tests' stochastic ball uses it).
pub const RANDOM_DELAY: &str = "sarita.schedule_random_delay";

fn native_error(name: &str, message: impl Into<String>) -> ScenarioRunError {
    ScenarioRunError::Native {
        name: name.to_string(),
        message: message.into(),
    }
}

fn schedule_random_delay(
    ctx: &mut HybridContext<'_>,
    args: &NativeArgs<'_>,
) -> Result<(), ScenarioRunError> {
    let tag = args
        .text
        .filter(|t| !t.is_empty())
        .ok_or_else(|| native_error(RANDOM_DELAY, "`text` must be the tag to schedule"))?;
    let max = match args.values {
        [m] if m.is_finite() && *m >= 0.0 && m.fract() == 0.0 && *m < 9.0e15 => *m,
        _ => {
            return Err(native_error(
                RANDOM_DELAY,
                "`args` must be [max_us], a whole number ≥ 0",
            ));
        }
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // checked whole, ≥ 0 and < 2^53 above
    let bound = max as u64 + 1;
    let delay = ctx.oracle().generator().next_u64() % bound;
    ctx.schedule(VirtualTime::from_micros(delay)?, 0, SimEvent::tagged(tag));
    Ok(())
}

/// The systems and native actions a scenario may name (see the module documentation).
#[derive(Clone, Debug, Default)]
pub struct ScenarioRegistry {
    /// Leaf system types for the document's `model`.
    pub systems: Registry,
    actions: BTreeMap<String, NativeAction>,
}

impl ScenarioRegistry {
    /// `systems` and no native action.
    #[must_use]
    pub fn new(systems: Registry) -> Self {
        Self {
            systems,
            actions: BTreeMap::new(),
        }
    }

    /// The built-in system library and the built-in native action [`RANDOM_DELAY`].
    #[must_use]
    pub fn built_in() -> Self {
        let mut registry = Self::new(Registry::built_in());
        registry.register_action(RANDOM_DELAY, schedule_random_delay);
        registry
    }

    /// Registers (or replaces) native action `name`.
    pub fn register_action(&mut self, name: &str, action: NativeAction) {
        self.actions.insert(name.to_string(), action);
    }

    /// Registers (or replaces) native system type `type_name` in `module` (the dynamics registry's `register`).
    pub fn register_system(&mut self, module: &str, type_name: &str, constructor: Constructor) {
        self.systems.register(module, type_name, constructor);
    }

    /// Native action `name`.
    #[must_use]
    pub fn action(&self, name: &str) -> Option<NativeAction> {
        self.actions.get(name).copied()
    }

    /// The native actions' names, sorted.
    pub fn action_names(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    pub(crate) fn actions(&self) -> &BTreeMap<String, NativeAction> {
        &self.actions
    }
}
