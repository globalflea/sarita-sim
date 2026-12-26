// Copyright (c) 2026 the Sarita project authors

//! Compile-time freeze of the API that Sarita Arena uses. Removing or renaming any path below fails
//! this crate's own tests. Additions to the crate are fine; changes to these names need the Arena owner.
//!
//! Provenance: collected 2026-11-16 from its sources (src, cli, live, js, tests, examples; 40
//! files, `js` has none) by a script that parsed every `use sarita_sim::…;` statement, including multi-line
//! and nested `{…}` lists, and every inline `sarita_sim::…` path outside `use` statements, after removing
//! `//` comments. 32 distinct paths: 25 at the crate root, 1 associated function (`Failure::new`), 6 in
//! `sarita_sim::verification`.

use sarita_sim::verification::{
    SimProperty, TemporalFormula, TraceEvaluator, TraceSample, Verdict, Witness,
};
use sarita_sim::{
    ChoiceEntry, ChoiceError, ChoiceKind, ChoiceLog, ChoiceOracle, ChoicePoint, Counterexample,
    Deviation, ExplorationReport, ExplorationStrategy, ExplorerError, ExploringOracle, Failure,
    LinkProperties, Progress, RngSnapshot, Routing, Scenario, ScenarioRun, ScheduleExplorer,
    SimulationClock, StopReason, VirtualMesh, VirtualTime, Xoshiro256StarStar,
};
use std::any::type_name;

fn oracle_trait<T: ?Sized + ChoiceOracle>() -> &'static str {
    type_name::<T>()
}

fn scenario_trait<S: Scenario>(scenario: &mut S, oracle: &mut dyn ChoiceOracle) -> bool {
    scenario.run(oracle).is_ok()
}

type ScenarioFn = fn(&mut dyn ChoiceOracle) -> Result<ScenarioRun<()>, ()>;

#[test]
fn every_path_sarita_arena_imports_still_exists() {
    let names = [
        // Crate root (25).
        type_name::<ChoiceEntry>(),
        type_name::<ChoiceError>(),
        type_name::<ChoiceKind>(),
        type_name::<ChoiceLog>(),
        oracle_trait::<dyn ChoiceOracle>(),
        type_name::<ChoicePoint>(),
        type_name::<Counterexample>(),
        type_name::<Deviation>(),
        type_name::<ExplorationReport>(),
        type_name::<ExplorationStrategy>(),
        type_name::<ExplorerError<()>>(),
        type_name::<ExploringOracle>(),
        type_name::<Failure>(),
        type_name::<LinkProperties>(),
        type_name::<Progress>(),
        type_name::<RngSnapshot>(),
        type_name::<Routing>(),
        type_name::<ScenarioFn>(),
        type_name::<ScenarioRun<()>>(),
        type_name::<ScheduleExplorer>(),
        type_name::<SimulationClock>(),
        type_name::<StopReason>(),
        type_name::<VirtualMesh>(),
        type_name::<VirtualTime>(),
        type_name::<Xoshiro256StarStar>(),
        // sarita_sim::verification (6).
        type_name::<SimProperty<()>>(),
        type_name::<TemporalFormula<()>>(),
        type_name::<TraceEvaluator>(),
        type_name::<TraceSample<()>>(),
        type_name::<Verdict>(),
        type_name::<Witness>(),
    ];
    assert_eq!(names.len(), 31);
    assert!(names.iter().all(|name| !name.is_empty()));

    // `Scenario` as a trait bound, with a plain function as the scenario.
    let mut scenario: ScenarioFn = |_| Err(());
    let mut rng = Xoshiro256StarStar::new(1);
    assert!(!scenario_trait(&mut scenario, &mut rng));

    // The associated function `Failure::new` (path 32).
    let failure = Failure::new("property", "description");
    assert_eq!(failure, Failure::new("property", "description"));
}
