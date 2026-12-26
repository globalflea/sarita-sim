// Copyright (c) 2026 the Sarita project authors

//! Swift `ChoiceReplayTests` on Swift's own mesh scenario (`tests/choice_mesh/`), with
//! Swift's assertions. The hybrid ones are in `tests/test_choice_replay_hybrid.rs`, the scrub ones in
//! `tests/test_scrubber_choices.rs`.
//!
//! | Swift test (ChoiceReplayTests) | Rust test |
//! | :--- | :--- |
//! | `meshRecordReplay` | `mesh_record_replay` |
//! | `forcingNaturalIsNoOp` | `forcing_natural_is_no_op` |
//! | `forcingOneDrop` | `forcing_one_drop` |
//! | `divergenceDetected` | `divergence_detected` |
//! | `hybridRecordReplay` | `hybrid_record_replay` (test_choice_replay_hybrid) |
//! | `devsScrubReRecords` | `a_recording_scrubbed_back_re_records_the_same_suffix` (test_scrubber_choices) |
//! | `hybridScrubReRecords` | `hybrid_scrub_re_records` (test_choice_replay_hybrid) |
//! | `hybridScrubRepositionsReplay` | `hybrid_scrub_repositions_replay` (test_choice_replay_hybrid) |
//! | `scrubNeedsChoiceIndex` | `an_oracle_scrub_needs_a_choice_index_and_changes_nothing_without_one` (test_scrubber_choices) |

mod choice_mesh;

use choice_mesh::{MeshScenario, TapOracle};
use sarita_sim::{
    ChoiceEntry, ChoiceError, ChoiceKind, ChoiceLog, ChoiceOracle, ForcingOracle, RecordingOracle,
    ReplayOracle, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

fn second() -> sarita_sim::VirtualTime {
    choice_mesh::ms(1_000)
}

/// A recording of the seed-21 mesh run, tapped.
type Tapped<B> = TapOracle<RecordingOracle<B>>;

fn forcing(forced: BTreeMap<usize, usize>) -> Tapped<ForcingOracle<Xoshiro256StarStar>> {
    let base = ForcingOracle::new(Xoshiro256StarStar::new(21), forced);
    TapOracle::new(RecordingOracle::new(base, Some(21)))
}

#[test]
fn mesh_record_replay() -> Result<(), ChoiceError> {
    let mut plain = Xoshiro256StarStar::new(21);
    let plain_trace = MeshScenario::standard(false).run(second(), &mut plain)?;

    let mut original = MeshScenario::standard(false);
    let mut recording = RecordingOracle::seeded(21);
    let trace = original.run(second(), &mut recording)?;
    assert_eq!(trace, plain_trace);
    assert_eq!(recording.generator().state(), plain.state());
    let outcomes = recording.log().outcomes();
    assert!(outcomes.contains(&1) && outcomes.contains(&0));
    assert!(
        recording
            .log()
            .entries
            .iter()
            .all(|e| e.point.kind == ChoiceKind::MeshDrop)
    );

    let log = ChoiceLog::decoded(&recording.log().encoded()?)?;
    let mut fresh = MeshScenario::standard(false);
    let mut replay = ReplayOracle::new(log)?;
    assert_eq!(fresh.run(second(), &mut replay)?, trace);
    assert!(replay.is_complete());
    assert_eq!(fresh.pending(), original.pending());
    assert_eq!(
        recording.generator().next_u64(),
        replay.generator().next_u64()
    );
    Ok(())
}

#[test]
fn forcing_natural_is_no_op() -> Result<(), ChoiceError> {
    let mut original = MeshScenario::standard(false);
    let mut recording = TapOracle::new(RecordingOracle::seeded(21));
    let trace = original.run(second(), &mut recording)?;

    let mut forced_run = MeshScenario::standard(false);
    let prefix = recording.base.log().outcomes();
    let base = ForcingOracle::with_prefix(Xoshiro256StarStar::new(21), &prefix);
    let mut forcing = TapOracle::new(RecordingOracle::new(base, Some(21)));
    assert_eq!(forced_run.run(second(), &mut forcing)?, trace);
    assert_eq!(forcing.base.log().entries, recording.base.log().entries);
    assert!(forcing.before == recording.before && forcing.after == recording.after);
    assert_eq!(forcing.state(), recording.state());
    assert_eq!(forced_run.pending(), original.pending());
    Ok(())
}

#[test]
fn forcing_one_drop() -> Result<(), ChoiceError> {
    let mut recording = TapOracle::new(RecordingOracle::seeded(21));
    let trace = MeshScenario::standard(false).run(second(), &mut recording)?;
    let outcomes = recording.base.log().outcomes();
    let k = (0..outcomes.len())
        .find(|&i| i >= outcomes.len() / 2 && outcomes[i] == 1)
        .expect("a drop in the second half");

    let mut forcing = forcing(BTreeMap::from([(k, 0)]));
    let forced_trace = MeshScenario::standard(false).run(second(), &mut forcing)?;
    let forced_log = &forcing.base.log().entries;
    let recorded = &recording.base.log().entries;
    assert_eq!(forced_log[..k], recorded[..k]);
    let expected = ChoiceEntry {
        point: recorded[k].point.clone(),
        outcome: 0,
    };
    assert_eq!(forced_log[k], expected);
    // Alignment: the generator is identical up to and through the forced choice.
    assert_eq!(forcing.before[..=k], recording.before[..=k]);
    assert_eq!(forcing.after[k], recording.after[k]);

    let split = (0..trace.len())
        .find(|&i| trace[i] != forced_trace[i])
        .expect("the runs differ");
    assert_eq!(forced_trace[..split], trace[..split]);
    let site = recorded[k].point.site.replace("->", ">");
    assert!(
        trace[split].ends_with(&format!("SEND {site} -1")),
        "{}",
        trace[split]
    );
    assert!(forced_trace[split].contains(&format!("SEND {site} ")));
    assert!(!forced_trace[split].ends_with(" -1"));
    let first = |line: &str| line.split(' ').next().map(str::to_owned);
    assert_eq!(first(&trace[split]), first(&forced_trace[split]));
    Ok(())
}

#[test]
fn divergence_detected() -> Result<(), ChoiceError> {
    let mut base = RecordingOracle::seeded(21);
    MeshScenario::standard(false).run(second(), &mut base)?;
    let mut extra = RecordingOracle::seeded(21);
    MeshScenario::standard(true).run(second(), &mut extra)?;
    let (b, e) = (&base.log().entries, &extra.log().entries);
    let first = (0..b.len().min(e.len()))
        .find(|&i| b[i].point != e[i].point)
        .expect("the logs differ");
    assert!(first > 10, "{first}");
    assert_eq!(e[first].point.site, "A->D");

    let mut replay_base = ReplayOracle::new(base.log().clone())?;
    let diverged = MeshScenario::standard(true).run(second(), &mut replay_base);
    assert_eq!(
        diverged,
        Err(ChoiceError::ReplayDiverged {
            index: first,
            expected: Box::new(b[first].point.clone()),
            actual: Box::new(e[first].point.clone()),
        })
    );

    let mut replay_extra = ReplayOracle::new(extra.log().clone())?;
    let diverged = MeshScenario::standard(false).run(second(), &mut replay_extra);
    assert_eq!(
        diverged,
        Err(ChoiceError::ReplayDiverged {
            index: first,
            expected: Box::new(e[first].point.clone()),
            actual: Box::new(b[first].point.clone()),
        })
    );
    Ok(())
}
