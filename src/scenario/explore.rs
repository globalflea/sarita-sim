// Copyright (c) 2026 the Sarita project authors

//! Exploring a scenario document: the explorer's `HybridScenario` built from
//! the document, each run a fresh model from [`super::build`]; the properties are the invariants and formulas of
//! the document's monitors, over one state that holds every monitor's signals in order. The options are JSON
//! ([`ExploreOptions`]); the result is an [`ExploreReport`] whose counterexamples carry their choice logs, which
//! [`super::ScenarioRun::replaying`] turns back into a run.

use super::build::{Built, build};
use super::doc::ScenarioDocument;
use super::error::{ScenarioError, ScenarioRunError};
use super::explore_report::{ExploreReport, explorer_error};
use super::handler::ScenarioHandler;
use super::monitor::{SignalNames, SignalProjection, Signals, formula, property};
use super::native::ScenarioRegistry;
use super::num::Num;
use super::validate::check_document;
use crate::choice::ChoiceKind;
use crate::event::{Scheduled, SimEvent};
use crate::explorer::{
    DEFAULT_SLICE_STEPS, ExplorationProperties, ExplorationStrategy, HybridExplorationModel,
    HybridScenario, Progress, ScheduleExplorer,
};
use crate::hybrid::{HybridContext, HybridHandler};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;
use thiserror::Error;

fn yes() -> bool {
    true
}

/// How to explore (JSON, schema 1). `seed` defaults to the scenario's `run.seed`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExploreOptions {
    /// Schema of the document ([`super::SCENARIO_SCHEMA`]).
    pub schema: u32,
    /// Which schedules to run.
    pub strategy: StrategyDoc,
    /// The model's seed (default: the scenario's `run.seed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// The most search runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<usize>,
    /// Stop at the first counterexample (default true).
    #[serde(default = "yes")]
    pub stop_at_first: bool,
    /// Minimise counterexamples (default true).
    #[serde(default = "yes")]
    pub minimise: bool,
    /// Deviate only at choice points of these kinds (`meshDrop`, `tieBreak`, `custom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deviation_kinds: Option<Vec<ChoiceKind>>,
    /// The step budget of one slice of a run: the cancel check runs between slices (default 10 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice_steps: Option<u64>,
}

/// The explorer's strategies, tagged by `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StrategyDoc {
    /// Every schedule with at most `max_deviations` deviations at choice indices below `max_choice_index`.
    DeviationBounded {
        /// The most deviations of a schedule.
        max_deviations: usize,
        /// Deviations only below this choice index.
        max_choice_index: usize,
    },
    /// Every outcome at every choice index below `max_choice_index`.
    Exhaustive {
        /// Deviations only below this choice index.
        max_choice_index: usize,
    },
    /// `runs` random runs flipping each choice with `flip_probability`, optionally cycling model `seeds`.
    Random {
        /// How many runs.
        runs: usize,
        /// The chance a choice deviates, in `[0, 1]`.
        flip_probability: Num,
        /// Model seeds to cycle through.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seeds: Option<Vec<u64>>,
    },
}

impl ExploreOptions {
    /// Parses and validates exploration options.
    ///
    /// # Errors
    /// [`ScenarioError::Parse`] or [`ScenarioError::Invalid`], naming the JSON path.
    pub fn from_json(text: &str) -> Result<Self, ScenarioError> {
        let options: Self = super::parse(text)?;
        super::validate::check_schema(options.schema, "schema")?;
        if options.slice_steps == Some(0) {
            return Err(ScenarioError::invalid(
                "slice_steps",
                "invalid_interval",
                "at least 1 step",
            ));
        }
        Ok(options)
    }

    fn explorer(&self, document: &ScenarioDocument) -> ScheduleExplorer {
        let strategy = match &self.strategy {
            StrategyDoc::DeviationBounded {
                max_deviations,
                max_choice_index,
            } => ExplorationStrategy::DeviationBounded {
                max_deviations: *max_deviations,
                max_choice_index: *max_choice_index,
            },
            StrategyDoc::Exhaustive { max_choice_index } => ExplorationStrategy::Exhaustive {
                max_choice_index: *max_choice_index,
            },
            StrategyDoc::Random {
                runs,
                flip_probability,
                seeds,
            } => ExplorationStrategy::Random {
                runs: *runs,
                flip_probability: flip_probability.get(),
                seeds: seeds.clone(),
            },
        };
        let mut explorer = ScheduleExplorer::new(strategy, self.seed.unwrap_or(document.run.seed));
        explorer.max_runs = self.max_runs;
        explorer.stop_at_first = self.stop_at_first;
        explorer.minimise = self.minimise;
        explorer.deviation_kinds = self
            .deviation_kinds
            .as_ref()
            .map(|k| k.iter().copied().collect::<BTreeSet<_>>());
        explorer
    }
}

/// Errors of one explored run: building the model, or running its handlers.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ExploreRunError {
    /// The model could not be built.
    #[error("{0}")]
    Build(ScenarioError),
    /// A handler failed.
    #[error("{0}")]
    Run(ScenarioRunError),
}

/// The scenario's handlers, their errors wrapped for the explorer.
pub struct ExploreHandler(ScenarioHandler);

impl HybridHandler<ExploreRunError> for ExploreHandler {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), ExploreRunError> {
        self.0.on_event(event, ctx).map_err(ExploreRunError::Run)
    }

    fn on_state_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), ExploreRunError> {
        self.0
            .on_state_event(event, ctx)
            .map_err(ExploreRunError::Run)
    }

    fn on_discrete_step(&mut self, ctx: &mut HybridContext<'_>) -> Result<(), ExploreRunError> {
        self.0.on_discrete_step(ctx).map_err(ExploreRunError::Run)
    }
}

/// The model of one explored run.
pub type ExploreModel = HybridExplorationModel<ExploreHandler, SignalProjection>;

/// Builds a fresh model per run.
pub type ExploreBuild = Box<dyn FnMut() -> Result<ExploreModel, ExploreRunError> + Send>;

/// The explorer's view of a scenario document.
pub type DocumentScenario =
    HybridScenario<ExploreHandler, SignalProjection, ExploreRunError, ExploreBuild>;

/// The properties of every monitor of `document` over one state (each monitor's signals at its offset), and the
/// projection reading that state. Property names must be unique across the monitors.
fn properties(
    document: &ScenarioDocument,
) -> Result<(ExplorationProperties<Signals>, SignalProjection), ScenarioError> {
    let mut props = ExplorationProperties::default();
    let mut signals = Vec::new();
    let mut seen = BTreeSet::new();
    let mut unique = |name: &str, path: String| {
        if seen.insert(name.to_string()) {
            Ok(())
        } else {
            let message = format!("a second property is called '{name}'");
            Err(ScenarioError::invalid(path, "duplicate_property", message))
        }
    };
    for (i, m) in document.monitors.iter().enumerate() {
        let names = SignalNames {
            names: Arc::new(m.signals.iter().map(|s| s.name.clone()).collect()),
            offset: signals.len(),
        };
        signals.extend(m.signals.iter().map(|s| (s.name.clone(), s.value.clone())));
        for (k, atom) in m.invariants.iter().enumerate() {
            unique(atom.name(), format!("monitors[{i}].invariants[{k}]"))?;
            props.invariants.push(property(atom, &names));
        }
        for (k, f) in m.formulas.iter().enumerate() {
            let path = format!("monitors[{i}].formulas[{k}]");
            unique(&f.name, path.clone())?;
            let built = formula(&f.formula, &names)
                .map_err(|e| ScenarioError::invalid(path, "invalid_formula", e.to_string()))?;
            props.bounded_formulas.push((f.name.clone(), built));
        }
    }
    Ok((props, SignalProjection::new(signals)))
}

/// The explorer's scenario for `document` (validated and built once here, so a bad document fails before the
/// search), with `registry` for the `model` systems and native actions.
///
/// # Errors
/// [`ScenarioError::Parse`] / [`ScenarioError::Invalid`] for the document.
pub fn document_scenario(
    document: &ScenarioDocument,
    registry: &ScenarioRegistry,
    slice_steps: Option<u64>,
) -> Result<DocumentScenario, ScenarioError> {
    check_document(document)?;
    build(document, registry)?;
    let (props, projection) = properties(document)?;
    let (doc, registry) = (document.clone(), registry.clone());
    let make: ExploreBuild = Box::new(move || {
        let Built {
            hybrid,
            handler,
            request,
            ..
        } = build(&doc, &registry).map_err(ExploreRunError::Build)?;
        let mut model = HybridExplorationModel::new(
            hybrid,
            ExploreHandler(handler),
            projection.clone(),
            request.until,
            request.sample_interval,
        );
        model.solver = request.solver;
        Ok(model)
    });
    let mut scenario = HybridScenario::new("scenario", props, make);
    scenario.slice_steps = slice_steps.unwrap_or(DEFAULT_SLICE_STEPS);
    Ok(scenario)
}

/// Explores `document` with `options`, asking `should_stop` before every run and between the slices of a run
/// (the cancel check). A stopped search returns what it has, marked `cancelled` and not `completed`.
///
/// # Errors
/// [`ScenarioError::Invalid`] for the document; [`ScenarioError::Explore`] when the explorer fails.
pub fn explore(
    document: &ScenarioDocument,
    options: &ExploreOptions,
    registry: &ScenarioRegistry,
    should_stop: &mut dyn FnMut(&Progress) -> bool,
) -> Result<ExploreReport, ScenarioError> {
    let mut scenario = document_scenario(document, registry, options.slice_steps)?;
    let explorer = options.explorer(document);
    let report = explorer
        .explore_until(&mut scenario, should_stop)
        .map_err(|e| explorer_error(&e))?;
    ExploreReport::new(&report)
}
