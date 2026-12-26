// Copyright (c) 2026 the Sarita project authors

//! `TimelineScrubber` on the queueing model of `scrub_support` (generator-drawing handlers, a resource): replay
//! exactness, determinism, the observer, and what a failure leaves behind.

mod scrub_support;

use sarita_sim::{
    ReplayError, RngSnapshot, ScrubError, SimError, SimEvent, SimulationResource, TimelineScrubber,
    TimelineScrubberObserver, VirtualTime, Xoshiro256StarStar,
};
use scrub_support::{Model, handle, run, run_plain, us};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

type Scrubber = TimelineScrubber<SimEvent>;

const ARRIVALS: [u64; 8] = [100, 200, 300, 400, 500, 600, 700, 800];
const KEYFRAMES: [u64; 4] = [0, 255, 455, 655];
const SEED: u64 = 7;

/// The original run to 900 µs with keyframes; returns it, its scrubber and the dispatched events.
fn original() -> (
    Model,
    Scrubber,
    Option<Xoshiro256StarStar>,
    Vec<(u64, String)>,
) {
    let mut model = Model::arrivals(&ARRIVALS);
    let mut scrubber = Scrubber::new();
    scrubber.register_resource("cpu");
    let mut rng = Some(Xoshiro256StarStar::new(SEED));
    let events = run(
        &mut model,
        &mut rng,
        900,
        &KEYFRAMES,
        &mut |targets, rng| {
            scrubber
                .capture_keyframe(targets, rng.as_ref(), BTreeMap::new())
                .unwrap();
        },
    )
    .unwrap();
    (model, scrubber, rng, events)
}

/// A fresh run of the original scenario to `target` µs: (model, generator state, dispatched).
fn fresh(target: u64) -> (Model, RngSnapshot, Vec<(u64, String)>) {
    let mut model = Model::arrivals(&ARRIVALS);
    let mut rng = Some(Xoshiro256StarStar::new(SEED));
    let events = run_plain(&mut model, &mut rng, target).unwrap();
    (model, RngSnapshot::of(rng.as_ref().unwrap()), events)
}

#[test]
fn the_model_is_deterministic_and_draws() {
    let (a, _, rng_a, events_a) = original();
    let (b, _, rng_b, events_b) = original();
    assert_eq!(events_a, events_b);
    assert_eq!(a.cpu_state(), b.cpu_state());
    assert_eq!(rng_a, rng_b);
    assert_ne!(rng_a, Some(Xoshiro256StarStar::new(SEED)), "handlers drew");
    assert!(events_a.iter().any(|(_, tag)| tag == "depart"));
    assert!(
        a.cpu.total_wait_time() > VirtualTime::ZERO,
        "someone queued"
    );
}

#[test]
fn scrub_back_then_forward_reproduces_the_original_run_exactly() {
    let (mut model, mut scrubber, rng_end, events) = original();
    let state_end = (model.cpu_state(), model.pending());
    for target in [300, 120, 655, 0, 455, 800] {
        let mut replayed = Vec::new();
        let result = scrubber
            .scrub(us(target), &mut model.targets(), |event, ctx| {
                replayed.push((event.time.as_micros(), event.payload.tag.clone()));
                handle(event, ctx)
            })
            .unwrap();
        let (expected, rng, fresh_events) = fresh(target);
        assert_eq!(result.time, us(target));
        assert_eq!(
            model.cpu_state(),
            expected.cpu_state(),
            "cpu bit for bit at {target}"
        );
        assert_eq!(model.pending(), expected.pending(), "pending at {target}");
        assert_eq!(
            RngSnapshot::of(result.rng.as_ref().unwrap()),
            rng,
            "rng at {target}"
        );
        // The replayed events are exactly the original run's events after the keyframe, in order.
        let kf = KEYFRAMES.iter().rev().find(|&&k| k <= target).unwrap();
        let tail: Vec<_> = fresh_events.into_iter().filter(|(t, _)| t > kf).collect();
        assert_eq!(replayed, tail, "events replayed to {target}");
    }
    // Back to the end: the run's end state again, metrics included.
    let mut rng = scrubber
        .scrub(us(900), &mut model.targets(), handle)
        .unwrap()
        .rng;
    assert_eq!((model.cpu_state(), model.pending()), state_end);
    assert_eq!(rng, rng_end);
    let metrics = model.cpu.metrics(us(900)).unwrap();
    let mut end = original().0;
    assert_eq!(
        format!("{metrics:?}"),
        format!("{:?}", end.cpu.metrics(us(900)).unwrap())
    );
    // And the run continues from there exactly as the original would.
    let (mut fresh_model, mut fresh_rng) = (end.clone(), Some(Xoshiro256StarStar::new(0)));
    fresh_rng.clone_from(&rng_end);
    end.fel.schedule(us(950), 0, SimEvent::new("arrive", "9"));
    fresh_model
        .fel
        .schedule(us(950), 0, SimEvent::new("arrive", "9"));
    model.fel.schedule(us(950), 0, SimEvent::new("arrive", "9"));
    run_plain(&mut model, &mut rng, 2_000).unwrap();
    run_plain(&mut fresh_model, &mut fresh_rng, 2_000).unwrap();
    assert_eq!(model.cpu_state(), fresh_model.cpu_state());
    assert_eq!(rng, fresh_rng);
    assert_eq!(events.len(), original().3.len());
}

#[test]
fn a_scrub_to_a_time_with_no_events_restores_and_moves_the_clock_only() {
    let (mut model, mut scrubber, _, _) = original();
    let mut handled = 0;
    let result = scrubber
        .scrub(us(270), &mut model.targets(), |event, ctx| {
            handled += 1;
            handle(event, ctx)
        })
        .unwrap();
    assert_eq!(handled, 0, "no event in (255, 270]");
    assert_eq!(result.time, us(270));
    assert_eq!(model.clock.now(), us(270));
    let (expected, rng, _) = fresh(270);
    assert_eq!(model.cpu_state(), expected.cpu_state());
    assert_eq!(model.pending(), expected.pending());
    assert_eq!(RngSnapshot::of(result.rng.as_ref().unwrap()), rng);
}

#[derive(Default)]
struct Log {
    calls: Vec<String>,
    refuse: bool,
}

struct Observer(Rc<RefCell<Log>>);

impl TimelineScrubberObserver for Observer {
    fn keyframe_captured(&mut self, time: VirtualTime) {
        self.0
            .borrow_mut()
            .calls
            .push(format!("captured {}", time.as_micros()));
    }

    fn rewound(
        &mut self,
        time: VirtualTime,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut log = self.0.borrow_mut();
        log.calls.push(format!("rewound {}", time.as_micros()));
        if log.refuse {
            return Err("nothing kept".into());
        }
        Ok(())
    }
}

#[test]
fn the_observer_follows_captures_and_rewinds_and_can_refuse() {
    let log = Rc::new(RefCell::new(Log::default()));
    let mut model = Model::arrivals(&ARRIVALS);
    let mut scrubber = Scrubber::new();
    scrubber.register_resource("cpu");
    scrubber.set_observer(Some(Box::new(Observer(log.clone()))));
    let mut rng = Some(Xoshiro256StarStar::new(SEED));
    run(&mut model, &mut rng, 900, &[0, 455], &mut |targets, rng| {
        scrubber
            .capture_keyframe(targets, rng.as_ref(), BTreeMap::new())
            .unwrap();
    })
    .unwrap();
    scrubber
        .scrub(us(500), &mut model.targets(), handle)
        .unwrap();
    assert_eq!(
        log.borrow().calls,
        ["captured 0", "captured 455", "rewound 455"]
    );

    log.borrow_mut().refuse = true;
    let before = (model.clock, model.pending(), model.cpu_state());
    let error = scrubber
        .scrub(us(100), &mut model.targets(), handle)
        .unwrap_err();
    assert_eq!(
        error,
        ReplayError::Scrub(ScrubError::Observer("nothing kept".into()))
    );
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
}

#[test]
fn a_restore_that_cannot_complete_changes_nothing() {
    let (mut model, mut scrubber, _, _) = original();
    let before = (model.clock, model.pending(), model.cpu_state());
    // The registered resource not lent.
    let mut targets = scrub_support::Model::targets(&mut model);
    targets.resources.clear();
    let error = scrubber.scrub(us(300), &mut targets, handle).unwrap_err();
    assert_eq!(
        error,
        ReplayError::Scrub(ScrubError::MissingResource("cpu".into()))
    );
    // A resource of another capacity under the registered id.
    let mut other = SimulationResource::new("cpu", 2).unwrap();
    let mut targets = scrub_support::Model::targets(&mut model);
    targets.resources = vec![&mut other];
    let error = scrubber.scrub(us(300), &mut targets, handle).unwrap_err();
    assert!(matches!(
        error,
        ReplayError::Scrub(ScrubError::InvalidSnapshot(_))
    ));
    assert_eq!((model.clock, model.pending(), model.cpu_state()), before);
    // Capturing without the registered resource records nothing.
    let mut targets = scrub_support::Model::targets(&mut model);
    targets.resources.clear();
    let error = scrubber
        .capture_keyframe(&targets, None, BTreeMap::new())
        .unwrap_err();
    assert_eq!(error, ScrubError::MissingResource("cpu".into()));
    assert_eq!(scrubber.store().len(), KEYFRAMES.len());
    assert_eq!(scrubber.sequence_counter(), KEYFRAMES.len() as u64);
}

#[test]
fn a_handler_error_stops_the_scrub_where_it_is_without_rollback() {
    let (mut model, mut scrubber, _, events) = original();
    let fail_at = events.iter().find(|(t, _)| *t > 455).unwrap().0;
    assert!(fail_at <= 600);
    let error = scrubber
        .scrub(us(600), &mut model.targets(), |event, ctx| {
            if event.time == us(fail_at) {
                return Err("boom".to_string());
            }
            handle(event, ctx)
        })
        .unwrap_err();
    assert_eq!(error, ReplayError::Handler("boom".to_string()));
    // Restored to 455, replayed up to the failing event, which is popped but not handled; the clock is at it.
    assert_eq!(model.clock.now(), us(fail_at));
    let (at_kf, _, _) = fresh(455);
    let mut expected_pending = at_kf.pending();
    expected_pending.retain(|(t, ..)| *t != us(fail_at));
    assert_eq!(model.pending(), expected_pending);
}

#[test]
fn an_event_due_before_the_clock_is_an_error_not_a_trap() {
    // Swift traps in the clock's precondition here.
    let mut model = Model::ticks(&[]);
    model.clock.advance_to(us(500)).unwrap();
    model.fel.schedule(us(100), 0, SimEvent::tagged("late"));
    let mut scrubber = Scrubber::new();
    scrubber
        .capture_keyframe(&model.targets(), None, BTreeMap::new())
        .unwrap();
    let error = scrubber
        .scrub(us(600), &mut model.targets(), handle)
        .unwrap_err();
    assert!(matches!(
        error,
        ReplayError::Scrub(ScrubError::Clock(SimError::NonMonotonicTime { .. }))
    ));
    assert_eq!(model.clock.now(), us(500));
}
