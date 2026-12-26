// Copyright (c) 2026 the Sarita project authors

//! The pacer driving the hybrid bridge (features `pacer` and `hybrid`): a paced run, in slices released by the wall
//! clock, ends bit for bit where the unpaced run ends; the bridge never runs ahead of the wall clock by more than
//! one slice; a paused bridge clock holds the pacer.

#![cfg(all(feature = "pacer", feature = "hybrid"))]

use sarita_sim::hybrid::sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Simulation, SystemId};
use sarita_sim::hybrid::{
    HybridContext, HybridHandler, HybridRunRequest, HybridRunSummary, HybridSimulation, NoHandler,
};
use sarita_sim::pacer::{
    HybridTarget, ManualWallClock, PaceStatus, Paced, Pacer, PacingMode, WallClock,
};
use sarita_sim::{
    FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime, Xoshiro256StarStar,
};
use std::time::Duration;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

struct Flip {
    plant: SystemId,
    force: f64,
}

impl HybridHandler<DynError> for Flip {
    fn on_event(
        &mut self,
        _event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        self.force = -self.force;
        let leaf = ctx.simulation_mut().model_mut().leaf_mut(self.plant)?;
        leaf.inputs.set_scalar("f", self.force)
    }
}

/// A mass-spring-damper whose force flips at 50, 150, …, 1950 ms; run to 2 s sampled every 10 ms.
fn model() -> (HybridSimulation, Flip, HybridRunRequest) {
    let mut sim = Simulation::new();
    let plant = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(plant, Some("plant")).unwrap();
    let mut bridge = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    for k in 0..20 {
        bridge
            .fel_mut()
            .schedule(ms(50 + 100 * k), 0, SimEvent::tagged("FORCE"));
    }
    let flip = Flip { plant, force: 1.0 };
    (bridge, flip, HybridRunRequest::new(ms(2_000), ms(10)))
}

fn state(bridge: &HybridSimulation, plant: SystemId) -> (u64, u64) {
    let leaf = bridge.simulation().model().leaf(plant).unwrap();
    let x1 = leaf.states.get_scalar("x1").unwrap();
    let x2 = leaf.states.get_scalar("x2").unwrap();
    (x1.to_bits(), x2.to_bits())
}

fn unpaced() -> ((u64, u64), HybridRunSummary) {
    let (mut bridge, mut flip, request) = model();
    let status = bridge
        .run(&request, &mut Xoshiro256StarStar::new(1), &mut flip, None)
        .unwrap();
    (state(&bridge, flip.plant), *status.finished().unwrap())
}

#[test]
fn a_paced_hybrid_run_ends_bit_for_bit_where_the_unpaced_run_ends() {
    let (reference, summary) = unpaced();
    let (bridge, flip, request) = model();
    let plant = flip.plant;
    let mut target = HybridTarget::new(bridge, request, Xoshiro256StarStar::new(1), flip);
    let mut pacer = Pacer::new(ManualWallClock::new(), PacingMode::Paced { speed: 4.0 }).unwrap();
    let mut ticks = 0;
    loop {
        let report = pacer.tick(&mut target).unwrap();
        // 16 ms frames at 4×: virtual time released is 64 ms per frame; one slice of overshoot at most.
        let wall = u64::try_from(pacer.clock().now().as_millis()).unwrap();
        assert!(
            report.reached <= ms(wall * 4 + 10),
            "{report:?} at {wall} ms"
        );
        if report.status == PaceStatus::Finished {
            break;
        }
        assert_ne!(report.status, PaceStatus::Behind);
        pacer.clock_mut().advance(Duration::from_millis(16));
        ticks += 1;
    }
    // 2 s of virtual time at 4× is 500 ms of wall time: 32 frames of 16 ms.
    assert_eq!(ticks, 32);
    assert_eq!(target.summary(), Some(&summary));
    assert_eq!(state(target.bridge(), plant), reference);
    assert_eq!(pacer.slips(), 0);
}

#[test]
fn run_for_and_step_drive_the_bridge_to_the_same_end() {
    let (reference, summary) = unpaced();
    for mode in [
        PacingMode::AsFastAsPossible,
        PacingMode::Paced { speed: 10.0 },
        PacingMode::Stepped {
            frame_rate_hz: 1_000.0,
        },
    ] {
        let (bridge, flip, request) = model();
        let plant = flip.plant;
        let mut target = HybridTarget::new(bridge, request, Xoshiro256StarStar::new(1), flip);
        target.slice_steps = 3;
        let mut pacer = Pacer::new(ManualWallClock::new(), mode).unwrap();
        pacer.step(&mut target).unwrap();
        let report = pacer.run_for(&mut target, Duration::from_secs(60)).unwrap();
        assert_eq!(report.status, PaceStatus::Finished, "{mode:?}");
        assert_eq!(target.summary(), Some(&summary), "{mode:?}");
        assert_eq!(state(target.bridge(), plant), reference, "{mode:?}");
        if let PacingMode::Paced { .. } = mode {
            assert_eq!(
                pacer.clock().now(),
                Duration::from_millis(200),
                "2 s at 10×"
            );
        }
    }
}

#[test]
fn a_paused_bridge_clock_holds_the_pacer() {
    let (bridge, _, request) = model();
    let mut target =
        HybridTarget::<_, _, DynError>::new(bridge, request, Xoshiro256StarStar::new(1), NoHandler);
    target.bridge_mut().clock_mut().pause();
    let mut pacer = Pacer::new(ManualWallClock::new(), PacingMode::AsFastAsPossible).unwrap();
    let report = pacer.tick(&mut target).unwrap();
    assert_eq!(report.status, PaceStatus::Held);
    assert_eq!(target.now(), VirtualTime::ZERO);
    target.bridge_mut().clock_mut().resume();
    assert_eq!(
        pacer.tick(&mut target).unwrap().status,
        PaceStatus::Finished
    );
}
