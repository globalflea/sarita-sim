// Copyright (c) 2026 the Sarita project authors

//! Schedule explorer: nondeterminism detection, a tie-order bug, and the deviation-kind filter (the Swift
//! reference's `ExplorerEnumerationGateTests` gate 3 and `ExplorerKernelGateTests` gate 5).

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint, Deviation, ExplorationStrategy,
    ExplorerError, Failure, LinkProperties, ScenarioRun, ScheduleExplorer, VirtualMesh,
    VirtualTime,
};
use std::collections::BTreeSet;

/// Three choices; the third's site changes on every run (state shared between runs: the bug being detected).
#[test]
fn a_scenario_that_does_not_repeat_its_decisions_is_reported_as_nondeterministic() {
    let mut calls = 0;
    let mut scenario = |oracle: &mut dyn ChoiceOracle| {
        calls += 1;
        for site in ["a".to_owned(), "b".to_owned(), format!("c{calls}")] {
            oracle.choose_bernoulli(&ChoicePoint::custom(site), 0.5)?;
        }
        Ok::<_, ChoiceError>(ScenarioRun::passed(()))
    };
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations: 1,
        max_choice_index: 500,
    };
    let error = ScheduleExplorer::new(strategy, 1)
        .explore(&mut scenario)
        .unwrap_err();
    // Schedules 1 and 2 deviate at choices 0 and 1; schedule 3 deviates at choice 2, whose site changed.
    assert!(
        matches!(
            error,
            ExplorerError::Nondeterministic {
                schedule: 3,
                index: 2,
                ..
            }
        ),
        "{error:?}"
    );
}

/// OPEN, LOG and WRITE are due at the same time; their order is a tie-break (natural: first in, first out). Two
/// pings over a lossy link come first. Writing before opening is the bug.
fn open_write(
    oracle: &mut dyn ChoiceOracle,
    choosing_ties: bool,
) -> Result<ScenarioRun<()>, ChoiceError> {
    let mesh = VirtualMesh::new(LinkProperties::new(
        VirtualTime::from_ticks(1_000_000),
        VirtualTime::ZERO,
        0.1,
    ));
    for _ in 0..2 {
        mesh.route("a", "b", VirtualTime::ZERO, oracle)?;
    }
    let mut due = vec!["OPEN", "LOG", "WRITE"];
    let mut open = false;
    while !due.is_empty() {
        let at = if choosing_ties && due.len() > 1 {
            oracle.choose(
                &ChoicePoint::new(ChoiceKind::TieBreak, "t=1s", due.len()),
                0,
            )?
        } else {
            0
        };
        match due.remove(at.min(due.len() - 1)) {
            "OPEN" => open = true,
            "WRITE" if !open => {
                let failure = Failure::new("no write before open", "WRITE ran before OPEN");
                return Ok(ScenarioRun::failed(
                    (),
                    failure.at(VirtualTime::from_ticks(1_000_000_000)),
                ));
            }
            _ => {}
        }
    }
    Ok(ScenarioRun::passed(()))
}

#[test]
fn a_tie_order_bug_is_found_only_when_ties_are_choice_points() {
    let explorer = ScheduleExplorer::new(
        ExplorationStrategy::DeviationBounded {
            max_deviations: 2,
            max_choice_index: 500,
        },
        2,
    );
    let fifo = explorer
        .explore(&mut |o: &mut dyn ChoiceOracle| open_write(o, false))
        .unwrap();
    assert!(fifo.completed && fifo.counterexamples.is_empty());
    assert_eq!(fifo.runs, 4, "the two pings only: 1 + 2 + 1");

    let mut ties = |o: &mut dyn ChoiceOracle| open_write(o, true);
    let report = explorer.explore(&mut ties).unwrap();
    let cx = &report.counterexamples[0];
    let tie = ChoicePoint::new(ChoiceKind::TieBreak, "t=1s", 3);
    let expected = Deviation {
        index: 2,
        point: tie,
        outcome: 2,
        natural: 0,
        probability: None,
    };
    assert_eq!(cx.deviations, [expected]);
    assert_eq!(
        (cx.likelihood(), cx.schedule),
        (None, 4),
        "natural, ping, ping, tie → LOG, tie → WRITE"
    );
    let decoded = sarita_sim::Counterexample::decoded(&cx.encoded().unwrap()).unwrap();
    ScheduleExplorer::replay(&decoded, &mut ties).unwrap();

    let mut only_ties = explorer.clone();
    only_ties.deviation_kinds = Some(BTreeSet::from([ChoiceKind::TieBreak]));
    only_ties.stop_at_first = false;
    let filtered = only_ties.explore(&mut ties).unwrap();
    assert!(filtered.counterexamples.iter().all(|c| {
        c.deviations
            .iter()
            .all(|d| d.point.kind == ChoiceKind::TieBreak)
    }));
    // Natural; then tie3 → LOG, tie3 → WRITE (fails), tie2 → WRITE; then after tie3 → LOG, tie2 → WRITE (fails).
    assert_eq!(filtered.runs, 1 + 3 + 1);
    let failing: Vec<usize> = filtered
        .counterexamples
        .iter()
        .map(|c| c.schedule)
        .collect();
    assert_eq!(failing, [2, 4]);
    assert!(
        filtered
            .coverage
            .contains("extensions of failing schedules not run")
    );
}
