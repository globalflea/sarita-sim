// Copyright (c) 2026 the Sarita project authors

//! The solver configuration (Swift `SimSolver`, `SimSolverKind`): constructors with Swift's defaults, names,
//! parsing, and (with the `serde` feature) Swift's `Codable` JSON spelling.

use sarita_sim_dynamics::{Solver, SolverKind};

#[test]
fn constructors_carry_swift_defaults() {
    let rk4 = Solver::rk4();
    assert_eq!(
        (rk4.kind, rk4.absolute_error, rk4.relative_error, rk4.dense_output),
        (SolverKind::Rk4, 0.0, 0.0, false)
    );
    let ck = Solver::cash_karp();
    assert_eq!(
        (ck.kind, ck.absolute_error, ck.relative_error, ck.dense_output),
        (SolverKind::Ck54, 1e-10, 1e-4, false)
    );
    let dp = Solver::dormand_prince5();
    assert_eq!(
        (dp.kind, dp.absolute_error, dp.relative_error, dp.dense_output),
        (SolverKind::Dp5, 1e-10, 1e-4, true)
    );
    assert!(
        !Solver::new(SolverKind::Dp5).dense_output,
        "SimSolver(kind:) defaults dense to false"
    );
    assert_eq!(Solver::default(), Solver::rk4(), "simulate's default solver");
    let hi = Solver::dormand_prince5()
        .with_tolerances(1e-10, 1e-6)
        .with_dense_output(false);
    assert_eq!((hi.relative_error, hi.dense_output), (1e-6, false));
}

#[test]
fn names_parse_and_display() {
    for (kind, name) in SolverKind::ALL.into_iter().zip(["rk4", "ck54", "dp5"]) {
        assert_eq!(kind.name(), name);
        assert_eq!(kind.to_string(), name);
        assert_eq!(name.parse::<SolverKind>(), Ok(kind));
        assert_eq!(Solver::new(kind).name(), name);
    }
    assert!("RK4".parse::<SolverKind>().is_err());
}

#[cfg(feature = "serde")]
#[test]
fn json_uses_swift_codable_spelling() -> Result<(), serde_json::Error> {
    let s = Solver::dormand_prince5().with_tolerances(1e-10, 1e-6);
    let json = serde_json::to_string(&s)?;
    assert_eq!(
        json,
        r#"{"kind":"dp5","absoluteError":1e-10,"relativeError":1e-6,"denseOutput":true}"#
    );
    let back: Solver =
        serde_json::from_str(r#"{"kind":"ck54","absoluteError":0.5,"relativeError":0.25,"denseOutput":false}"#)?;
    assert_eq!(back, Solver::cash_karp().with_tolerances(0.5, 0.25));
    assert_eq!(serde_json::from_str::<Solver>(&json)?, s);
    Ok(())
}
