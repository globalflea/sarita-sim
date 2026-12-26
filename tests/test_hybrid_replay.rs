// Copyright (c) 2026 the Sarita project authors

//! Replay check: a scrub to time t leaves exactly the state of a fresh run stopped at t (model with stores,
//! pending events and counters, clock, generator, choice index and log, run position with step size and last
//! sample index), for every solver; with feature `journal` also from the store recovered from the run's journal
//! (put in place of the bridge's own); and over random event schedules and scrub targets (proptest, fixed seed).
//!
//! Event ids are left out of the comparison: an event list never reissues an id, so the replay's events get new
//! ones (Swift's are random UUIDs and its check leaves them out too).

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SimSnapshot, Solver};
use sarita_sim::hybrid::{HybridError, HybridRunState, HybridSimulation};
use sarita_sim::{
    ChoiceOracle, RecordingOracle, RngSnapshot, SimEvent, VirtualTime, Xoshiro256StarStar,
};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// What a scrub must reproduce.
#[derive(Debug, PartialEq)]
struct Reached {
    model: SimSnapshot,
    pending: Vec<(VirtualTime, i32, u64, SimEvent)>,
    sequence_counter: u64,
    clock: VirtualTime,
    generator: RngSnapshot,
    choice_index: Option<usize>,
    run: Option<HybridRunState>,
}

fn reached(hybrid: &HybridSimulation, oracle: &mut dyn ChoiceOracle) -> Result<Reached> {
    let fel = hybrid.fel().snapshot();
    Ok(Reached {
        model: hybrid.simulation().snapshot()?,
        pending: fel
            .pending
            .into_iter()
            .map(|e| (e.time, e.priority, e.sequence, e.payload))
            .collect(),
        sequence_counter: fel.sequence_counter,
        clock: hybrid.clock().now(),
        generator: RngSnapshot::of(oracle.generator()),
        choice_index: oracle.choice_index(),
        run: hybrid.run_state(),
    })
}

/// The choice ball with `kicks` instead of the one at 750 ms.
fn ball(kicks: Option<&[u64]>) -> (HybridSimulation, BallHandler) {
    let (mut hybrid, id) = stochastic_ball();
    if let Some(kicks) = kicks {
        hybrid.fel_mut().clear();
        for &t in kicks {
            hybrid
                .fel_mut()
                .schedule(us(t), 0, SimEvent::tagged("KICK"));
        }
    }
    (
        hybrid,
        BallHandler {
            ball: id,
            choice: true,
        },
    )
}

fn run_to(
    hybrid: &mut HybridSimulation,
    handler: &mut BallHandler,
    oracle: &mut dyn ChoiceOracle,
    until: VirtualTime,
    solver: Solver,
    kf: VirtualTime,
) -> Result<()> {
    let req = ball_request(until).with_solver(solver).with_keyframes(kf);
    let status = hybrid.run(&req, oracle, handler, None)?;
    assert!(status.finished().is_some_and(|s| s.reached == until));
    Ok(())
}

/// A fresh run to `target`.
fn fresh(
    kicks: Option<&[u64]>,
    oracle: &mut dyn ChoiceOracle,
    target: VirtualTime,
    solver: Solver,
    kf: VirtualTime,
) -> Result<Reached> {
    let (mut hybrid, mut handler) = ball(kicks);
    run_to(&mut hybrid, &mut handler, oracle, target, solver, kf)?;
    reached(&hybrid, oracle)
}

fn scrub(
    hybrid: &mut HybridSimulation,
    handler: &mut BallHandler,
    oracle: &mut dyn ChoiceOracle,
    target: VirtualTime,
) -> Result<()> {
    let status = hybrid.scrub(target, None, oracle, handler, None)?;
    assert!(status.finished().is_some_and(|s| s.reached == target));
    Ok(())
}

#[test]
fn a_scrub_equals_a_fresh_run_to_its_target_for_every_solver() -> Result<()> {
    for solver in [
        Solver::rk4(),
        Solver::cash_karp(),
        Solver::dormand_prince5(),
        Solver::dormand_prince5().with_dense_output(false),
    ] {
        let (mut hybrid, mut handler) = ball(None);
        let mut oracle = RecordingOracle::seeded(7);
        run_to(
            &mut hybrid,
            &mut handler,
            &mut oracle,
            secs(6),
            solver,
            ms(500),
        )?;
        let full_log = oracle.log().clone();
        for target in [
            ms(2_250),
            ms(730),
            VirtualTime::ZERO,
            ms(4_200),
            secs(1),
            us(5_999_999),
            secs(6),
        ] {
            scrub(&mut hybrid, &mut handler, &mut oracle, target)?;
            let mut reference = RecordingOracle::seeded(7);
            let expected = fresh(None, &mut reference, target, solver, ms(500))?;
            assert_eq!(
                reached(&hybrid, &mut oracle)?,
                expected,
                "{} at {target:?}",
                solver.name()
            );
            assert_eq!(
                oracle.log(),
                reference.log(),
                "{} at {target:?}: the log",
                solver.name()
            );
        }
        assert_eq!(
            oracle.log(),
            &full_log,
            "back at the end, the log is the original's"
        );
    }
    Ok(())
}

#[cfg(feature = "journal")]
mod journal_support;

#[cfg(feature = "journal")]
#[test]
fn a_scrub_from_the_recovered_journal_equals_a_fresh_run() -> Result<()> {
    use sarita_sim::checkpoint::JournalOptions;
    use sarita_sim::hybrid::HybridKeyframeState;
    use sarita_sim::{CheckpointStore, WALSyncPolicy};
    for target in [ms(2_250), ms(4_200), ms(500)] {
        let dir = journal_support::TempDir::new("hybrid-replay");
        let (mut hybrid, mut handler) = ball(None);
        let options = JournalOptions {
            sync_policy: WALSyncPolicy::Always,
            max_segment_bytes: 16_384,
        };
        hybrid
            .store_mut()
            .attach_journal(dir.path(), options)
            .expect("journal");
        let mut oracle = Xoshiro256StarStar::new(7);
        run_to(
            &mut hybrid,
            &mut handler,
            &mut oracle,
            secs(6),
            Solver::dormand_prince5(),
            ms(500),
        )?;
        hybrid.store_mut().close_journal().expect("closed");
        let (store, _) =
            CheckpointStore::<SimEvent, HybridKeyframeState>::recover_journal(dir.path())
                .expect("recovered");
        assert!(
            store.all().eq(hybrid.store().all()),
            "the recovered store is the original"
        );
        // The recovered store replaces the bridge's (a keyframe holds history lengths, not histories, so the model
        // must be the one that recorded them); the generator starts anywhere.
        *hybrid.store_mut() = store;
        let mut any = Xoshiro256StarStar::new(999);
        scrub(&mut hybrid, &mut handler, &mut any, target)?;
        let expected = fresh(
            None,
            &mut Xoshiro256StarStar::new(7),
            target,
            Solver::dormand_prince5(),
            ms(500),
        )?;
        assert_eq!(
            reached(&hybrid, &mut any)?,
            expected,
            "recovered, at {target:?}"
        );
    }
    Ok(())
}

fn config() -> Config {
    Config {
        cases: 24,
        rng_seed: RngSeed::Fixed(0x4859_4252_4944_5250),
        failure_persistence: None,
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    /// Random kick schedules (1-6 kicks, any µs in 3 s), solver, keyframe interval, seed and up to four scrub
    /// targets (any µs): every scrub equals a fresh run to its target.
    #[test]
    fn scrubs_over_random_schedules_equal_fresh_runs(
        kicks in prop::collection::vec(1u64..3_000_000, 1..6),
        targets in prop::collection::vec(0u64..=3_000_000, 1..5),
        solver in 0usize..3,
        kf in prop::sample::select(vec![100_000u64, 250_000, 700_000]),
        seed in any::<u64>(),
    ) {
        let solver = [Solver::rk4(), Solver::cash_karp(), Solver::dormand_prince5()][solver];
        let (mut hybrid, mut handler) = ball(Some(&kicks));
        let mut oracle = RecordingOracle::new(Xoshiro256StarStar::new(seed), Some(seed));
        run_to(&mut hybrid, &mut handler, &mut oracle, secs(3), solver, us(kf)).expect("run");
        for target in targets {
            scrub(&mut hybrid, &mut handler, &mut oracle, us(target)).expect("scrub");
            let mut reference = RecordingOracle::new(Xoshiro256StarStar::new(seed), Some(seed));
            let expected = fresh(Some(&kicks), &mut reference, us(target), solver, us(kf)).expect("fresh");
            prop_assert_eq!(reached(&hybrid, &mut oracle).expect("state"), expected);
            prop_assert_eq!(oracle.log(), reference.log());
        }
    }
}
