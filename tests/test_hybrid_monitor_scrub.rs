// Copyright (c) 2026 the Sarita project authors

//! A monitor lent to a hybrid run, then scrubbed (`HybridTraceMonitor`), the Swift reference's
//! `HybridMonitorScrubTests` with Swift's expected values; the reference is always the same model run without a
//! scrub. Plus the defects the port fixes.
//!
//! | Swift test (file)                                         | Rust test                                              |
//! | :-------------------------------------------------------- | :----------------------------------------------------- |
//! | `scrubbedEqualsUnscrubbed` (HybridMonitorScrubTests), rk4 and dp5 | `run_scrub_back_run_on_equals_an_unscrubbed_run` |
//! | `violationDisappearsAndReappears` (HybridMonitorScrubTests) | `a_violation_disappears_on_scrubbing_back_and_reappears` |
//! | `attachedTooLate` (HybridMonitorScrubTests)               | `a_monitor_lent_after_a_keyframe_cannot_rewind_to_it`   |
//! | (none: a defect of Swift)                                 | `a_model_that_refuses_its_snapshot_leaves_the_monitor_as_it_was` |
//! | (none: a defect of Swift)                                 | `a_refused_observation_is_not_recorded`                 |
//! | (none: Rust-only ordering, the oracle moved before the refusal) | `a_refused_rewind_leaves_the_oracle_where_it_was` |

#![cfg(feature = "hybrid")]

mod hybrid_monitor_support;

use hybrid_monitor_support::*;
use sarita_sim::hybrid::HybridError;
use sarita_sim::hybrid::sarita_sim_dynamics::library::MassSpringDamper;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, LeafSystem, Solver};
use sarita_sim::verification::{
    HybridMonitorError, HybridTraceMonitor, SimProperty, TemporalFormula as F, TraceMonitor,
    TraceMonitorError,
};
use sarita_sim::{RecordingOracle, VirtualTime, Xoshiro256StarStar};

type Recorded = KickedOscillator<RecordingOracle<Xoshiro256StarStar>>;

/// "Within 2 s of every observation, |x1| ≤ 0.5 at some observation" (bounded, so the monitor buffers it).
fn settles() -> Vec<(String, F<OscillatorState>)> {
    let small = SimProperty::at_most("|x1| ≤ 0.5", 0.5, |s: &OscillatorState| s.x1.abs());
    vec![(
        "settles".to_owned(),
        F::eventually_within(secs(2), F::atom(small)),
    )]
}

fn model(solver: Solver, seed: u64, stop_on_violation: bool, bounded: bool) -> Recorded {
    let options = Options {
        kick_probability: Some(0.3),
        stop_on_violation,
        keeps_trace: true,
        bounded_formulas: if bounded { settles() } else { Vec::new() },
        ..Options::default()
    };
    KickedOscillator::new(solver, RecordingOracle::seeded(seed), options)
}

fn rendered_violation(model: &Recorded) -> String {
    format!("{:?}", model.observer.monitor().first_violation())
}

fn rendered_reports(model: &Recorded) -> String {
    format!("{:?}", model.observer.monitor().finish().unwrap())
}

#[test]
fn run_scrub_back_run_on_equals_an_unscrubbed_run() {
    for solver in [Solver::rk4(), Solver::dormand_prince5()] {
        let keyframes = Some(secs(2));
        let mut reference = model(solver, 42, false, true);
        reference.run(solver, secs(20), keyframes).unwrap();

        let mut scrubbed = model(solver, 42, false, true);
        scrubbed.run(solver, secs(12), keyframes).unwrap();
        // Back to the tick at 5 s: restores the keyframe at 4 s and replays one tick. Then on to 20 s.
        let back = scrubbed.scrub(secs(5)).unwrap();
        assert_eq!(back.reached, secs(5));
        assert_eq!(
            scrubbed.observer.trace().last().map(|s| s.time),
            Some(secs(5))
        );
        let summary = scrubbed.run(solver, secs(20), keyframes).unwrap();
        assert_eq!(summary.reached, secs(20));

        let (expected, actual) = (&reference.observer, &scrubbed.observer);
        assert_eq!(
            actual.monitor().observation_count(),
            expected.monitor().observation_count()
        );
        assert_eq!(rendered_reports(&scrubbed), rendered_reports(&reference));
        assert_eq!(
            rendered_violation(&scrubbed),
            rendered_violation(&reference)
        );
        // The kicks do violate the energy property.
        assert!(expected.monitor().first_violation().is_some());
        let times = |m: &HybridTraceMonitor<OscillatorProjection>| -> Vec<VirtualTime> {
            m.trace().iter().map(|s| s.time).collect()
        };
        assert_eq!(times(actual), times(expected));
        let bits = |m: &HybridTraceMonitor<OscillatorProjection>| -> Vec<[u64; 3]> {
            m.trace()
                .iter()
                .map(|s| {
                    [
                        s.state.x1.to_bits(),
                        s.state.x2.to_bits(),
                        s.state.energy.to_bits(),
                    ]
                })
                .collect()
        };
        assert_eq!(bits(actual), bits(expected));
        let choices = |m: &HybridTraceMonitor<OscillatorProjection>| -> Vec<Option<usize>> {
            m.trace().iter().map(|s| s.choice_index).collect()
        };
        assert_eq!(choices(actual), choices(expected));
        assert_eq!(scrubbed.oracle.log(), reference.oracle.log());
    }
}

#[test]
fn a_violation_disappears_on_scrubbing_back_and_reappears() {
    let solver = Solver::rk4();
    // The first seed whose first kick comes at 4 s or later, so the keyframe restored lies before it.
    let seed = (1..=1_000)
        .find(|s| first_kick(*s, 0.3) >= 4)
        .expect("a seed");
    let kick = first_kick(seed, 0.3);
    let mut model = model(solver, seed, true, false);
    let first = model.run(solver, secs(30), Some(secs(2))).unwrap();
    assert!(first.stopped_by_observer && first.reached == secs(kick));
    let witness = rendered_violation(&model);
    assert!(witness.starts_with("Some((\"energy\", "), "{witness}");

    // One tick before the kick, i.e. before the violation; the keyframe restored lies before that.
    let back = model.scrub(secs(kick - 1)).unwrap();
    assert!(back.reached == secs(kick - 1) && !back.stopped_by_observer);
    assert!(model.observer.monitor().first_violation().is_none());
    let energy = model.observer.monitor().finish().unwrap().remove(0);
    assert!(energy.name == "energy" && energy.verdict.is_satisfied());
    assert_eq!(
        model.observer.trace().last().map(|s| s.time),
        Some(secs(kick - 1))
    );

    let again = model.run(solver, secs(30), Some(secs(2))).unwrap();
    assert!(again.stopped_by_observer && again.reached == first.reached);
    assert_eq!(rendered_violation(&model), witness);
}

#[test]
fn a_monitor_lent_after_a_keyframe_cannot_rewind_to_it() {
    let solver = Solver::rk4();
    let mut model = KickedOscillator::new(solver, no_oracle(), Options::default());
    // Swift attaches a new observer here; in Rust a fresh monitor replaces the model's.
    model.run(solver, secs(3), Some(secs(2))).unwrap();
    let late = TraceMonitor::new(Vec::new(), Vec::new(), Vec::new(), true).unwrap();
    model.observer =
        HybridTraceMonitor::new(late, OscillatorProjection { plant: model.plant }, false);
    model.run(solver, secs(5), Some(secs(2))).unwrap();
    let observed = model.observer.monitor().observation_count();
    let generator = model.oracle.clone();

    let error = model.scrub(secs(3)).unwrap_err();
    let refused = TraceMonitorError::NoKeyframeState { at: secs(2) };
    assert_eq!(
        error,
        HybridError::Observer(HybridMonitorError::Monitor(refused))
    );
    assert_eq!(model.observer.monitor().observation_count(), observed);
    assert_eq!(model.hybrid.clock().now(), secs(5));
    // Nothing changed before the refusal: not the generator either (Swift copies its oracle; Rust asks first).
    assert_eq!(model.oracle, generator);
    // The keyframe at 4 s was captured with the monitor lent, so a scrub to it works.
    let summary = model.scrub(ms(4_500)).unwrap();
    assert_eq!(summary.reached, ms(4_500));
}

/// Swift rewinds the observer before it restores the model,
/// and `restore(from:)` throws for a snapshot that does not fit the model: the monitor is then rewound to the
/// keyframe, its later keyframe states dropped, while model, clock and event list stay where they were, so a run
/// that goes on reports what a run with that stretch cut out would. Rust restores the model first.
#[test]
fn a_model_that_refuses_its_snapshot_leaves_the_monitor_as_it_was() {
    let solver = Solver::rk4();
    let mut model = model(solver, 42, false, true);
    model.run(solver, secs(7), Some(secs(2))).unwrap();
    let observed = model.observer.monitor().observation_count();
    let trace = model.observer.trace().len();
    let kept: Vec<VirtualTime> = model.observer.kept_keyframes().collect();
    // A system added after the keyframes: their snapshots no longer fit the model.
    let sim = model.hybrid.simulation_mut();
    let extra = sim
        .model_mut()
        .insert_leaf(LeafSystem::new(MassSpringDamper::build));
    sim.model_mut().add_root(extra, Some("extra")).unwrap();

    let error = model.scrub(secs(3)).unwrap_err();
    assert!(
        matches!(
            error,
            HybridError::Dynamics(DynError::InvalidConfiguration(_))
        ),
        "{error:?}"
    );
    assert_eq!(model.observer.monitor().observation_count(), observed);
    assert_eq!(model.observer.trace().len(), trace);
    assert_eq!(model.observer.kept_keyframes().collect::<Vec<_>>(), kept);
    assert_eq!(kept, [0, 2, 4, 6].map(secs));
    assert_eq!(model.hybrid.clock().now(), secs(7));
}

/// The refusal comes before the oracle moves: Swift restores a copy of its oracle and assigns it after the observer
/// agreed; the Rust bridge moves the lent oracle in place, so it asks the observer first (`can_rewind`).
#[test]
fn a_refused_rewind_leaves_the_oracle_where_it_was() {
    let solver = Solver::rk4();
    let mut model = model(solver, 42, false, false);
    model.run(solver, secs(3), Some(secs(2))).unwrap();
    let late = TraceMonitor::new(Vec::new(), Vec::new(), Vec::new(), false).unwrap();
    model.observer =
        HybridTraceMonitor::new(late, OscillatorProjection { plant: model.plant }, false);
    model.run(solver, secs(5), Some(secs(2))).unwrap();
    let oracle = model.oracle.clone();
    assert_eq!(oracle.log().entries.len(), 5, "one choice per tick");

    assert!(matches!(
        model.scrub(secs(3)),
        Err(HybridError::Observer(HybridMonitorError::Monitor(_)))
    ));
    assert_eq!(model.oracle.log(), oracle.log());
    assert_eq!(model.oracle.base(), oracle.base());
}

/// Swift appends the sample to the trace before the monitor checks it, so an observation the monitor refuses (time
/// going back) stays in the
/// trace that an offline pass reads afterwards. Rust records it only once the monitor took it.
#[test]
fn a_refused_observation_is_not_recorded() {
    use sarita_sim::hybrid::HybridRunObserver;
    use sarita_sim::{SimObservation, SimObservationPoint};
    let (sim, plant) = oscillator(1.0);
    let monitor = TraceMonitor::new(Vec::new(), Vec::new(), Vec::new(), false).unwrap();
    let mut observer = HybridTraceMonitor::new(monitor, OscillatorProjection { plant }, true);
    let at = |t| SimObservation::new(SimObservationPoint::Sample(0), t, None);
    let mut observe = |t| {
        HybridRunObserver::<HybridMonitorError<ModelError>>::observe(&mut observer, &at(t), &sim)
    };
    assert_eq!(observe(secs(2)), Ok(false));
    assert!(matches!(
        observe(secs(1)),
        Err(HybridMonitorError::Trace(_))
    ));
    assert_eq!(observer.trace().len(), 1);
    assert_eq!(observer.monitor().observation_count(), 1);
}
