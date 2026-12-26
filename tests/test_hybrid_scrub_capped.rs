// Copyright (c) 2026 the Sarita project authors

//! A scrub must not replay events past a capped clock's `max_duration` (for the DEVS scrub see
//! `src/checkpoint/scrub.rs`); the hybrid scrub re-runs the bridge, which ends a run at the clock's cap (the
//! summary's `reached`) and moves the clock before it pops an event. This pins it: on a
//! capped clock a scrub ends exactly as a fresh run does (time reached, pending events, histories, generator).

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::{HybridError, HybridRunStatus, HybridSimulation};
use sarita_sim::{SimulationClock, VirtualTime, Xoshiro256StarStar};

/// Where a capped run stopped: the time reached, the clock, the pending events, the stored times and `h`, the next
/// draw.
type Outcome = (
    VirtualTime,
    VirtualTime,
    Vec<VirtualTime>,
    Vec<f64>,
    Vec<u64>,
    u64,
);

fn capped_ball() -> (HybridSimulation, SystemId, BallHandler, Xoshiro256StarStar) {
    let (mut hybrid, ball) = stochastic_ball();
    *hybrid.clock_mut() = SimulationClock::with_max_duration(ms(2_500));
    let handler = BallHandler {
        ball,
        choice: false,
    };
    (hybrid, ball, handler, Xoshiro256StarStar::new(3))
}

fn outcome(
    result: Result<HybridRunStatus, HybridError<DynError>>,
    hybrid: &HybridSimulation,
    ball: SystemId,
    oracle: &Xoshiro256StarStar,
) -> Outcome {
    let reached = result.expect("run").finished().expect("finished").reached;
    let sim = hybrid.simulation();
    let h = series(sim, ball, "h").iter().map(|x| x.to_bits()).collect();
    (
        reached,
        hybrid.clock().now(),
        hybrid.fel().iter().map(|e| e.time).collect(),
        times(sim, ball),
        h,
        oracle.clone().next_u64(),
    )
}

#[test]
fn a_hybrid_scrub_on_a_capped_clock_ends_as_a_fresh_run() {
    let (mut hybrid, ball, mut handler, mut oracle) = capped_ball();
    let fresh = hybrid.run(&ball_request(secs(6)), &mut oracle, &mut handler, None);
    let fresh = outcome(fresh, &hybrid, ball, &oracle);
    assert_eq!(
        (fresh.0, fresh.1),
        (ms(2_500), ms(2_500)),
        "the fresh run stops at the cap"
    );
    assert!(!fresh.2.is_empty(), "an event past the cap stays pending");
    assert!(fresh.2.iter().all(|&t| t > ms(2_500)));

    let (mut hybrid, ball, mut handler, mut oracle) = capped_ball();
    let status = hybrid.run(&ball_request(secs(2)), &mut oracle, &mut handler, None);
    assert!(status.expect("run to 2 s").finished().is_some());
    let scrubbed = hybrid.scrub(secs(6), None, &mut oracle, &mut handler, None);
    assert_eq!(outcome(scrubbed, &hybrid, ball, &oracle), fresh);
}
