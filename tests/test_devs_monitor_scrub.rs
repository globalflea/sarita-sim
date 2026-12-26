// Copyright (c) 2026 the Sarita project authors

//! A trace monitor across scrubs of an event-list run (`DevsTraceMonitor`), the Swift reference's
//! `DEVSMonitorScrubTests` with Swift's expected values.
//!
//! | Swift test (file)                                      | Rust test                                                |
//! | :----------------------------------------------------- | :------------------------------------------------------- |
//! | `scrubbedEqualsUnscrubbed` (DEVSMonitorScrubTests)     | `run_scrub_back_run_on_equals_an_unscrubbed_run`         |
//! | `violationDisappearsAndReappears` (DEVSMonitorScrubTests) | `a_violation_disappears_on_scrubbing_back_and_reappears` |
//! | `restoreWithoutKeptState` (DEVSMonitorScrubTests)      | `a_restore_the_monitor_kept_nothing_for_changes_nothing` |
//! | `devsWrapper` (TraceMonitorTests), the wrapper itself  | `the_wrapper_stops_the_run_at_the_first_violation`       |

use sarita_sim::verification::{
    DevsMonitorError, DevsTraceMonitor, SimProperty, TemporalFormula as F, TraceMonitor,
    TraceMonitorError,
};
use sarita_sim::{
    ChoiceOracle, ChoicePoint, FutureEventList, RecordingOracle, ReplayContext, ScrubResult,
    ScrubTargets, SimEvent, SimulationClock, TimelineScrubber, VirtualTime, Xoshiro256StarStar,
};
use std::collections::BTreeMap;

type Oracle = RecordingOracle<Xoshiro256StarStar>;
type Error = DevsMonitorError<sarita_sim::ChoiceError>;

const P: f64 = 0.2;

fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).expect("small")
}

fn secs(n: u64) -> VirtualTime {
    VirtualTime::from_secs(n).expect("small")
}

/// The tick handler: spikes (level 1) with probability `P`, a Bernoulli choice on the run's oracle; the level is
/// the state the monitor checks.
fn tick(
    _event: &sarita_sim::Scheduled<SimEvent>,
    ctx: &mut ReplayContext<'_, '_, SimEvent, Oracle>,
) -> Result<f64, sarita_sim::ChoiceError> {
    let spike = ctx
        .generator()
        .choose_bernoulli(&ChoicePoint::custom("spike"), P)?;
    Ok(if spike { 1.0 } else { 0.0 })
}

/// Swift `SpikeRun`: ticks at 1…20 s (made-up input), each spiking with probability 0.2. The monitor watches "no
/// spike" and, bounded, "a calm tick within 3 s"; it never stops the run. Keyframes after the ticks at even seconds.
struct SpikeRun {
    fel: FutureEventList<SimEvent>,
    clock: SimulationClock,
    scrubber: TimelineScrubber<SimEvent>,
    monitor: DevsTraceMonitor<f64>,
    oracle: Oracle,
    /// Whether captures tell the monitor (Swift's `setObserver(nil)`).
    attached: bool,
}

impl SpikeRun {
    fn new(seed: u64) -> Self {
        let calm = F::atom(SimProperty::at_most("calm", 0.5, |x: &f64| *x));
        let monitor = TraceMonitor::new(
            vec![SimProperty::at_most("no spike", 0.5, |x: &f64| *x)],
            Vec::new(),
            vec![(
                "calm within 3s".to_owned(),
                F::eventually_within(secs(3), calm),
            )],
            false,
        )
        .expect("bounded");
        let mut fel = FutureEventList::new();
        for k in 1..=20 {
            fel.schedule(secs(k), 0, SimEvent::tagged("tick"));
        }
        Self {
            fel,
            clock: SimulationClock::new(),
            scrubber: TimelineScrubber::new(),
            monitor: DevsTraceMonitor::new(monitor),
            oracle: RecordingOracle::seeded(seed),
            attached: true,
        }
    }

    /// Handles every tick due up to `until`, capturing a keyframe after each tick at an even second.
    fn run(&mut self, until: VirtualTime) -> Result<(), Error> {
        while let Some(event) = self.fel.peek().filter(|e| e.time <= until).cloned() {
            self.fel.pop();
            self.clock.advance_to(event.time).expect("forward");
            let mut targets = ScrubTargets::new(&mut self.clock, &mut self.fel);
            let mut ctx = ReplayContext::new(&mut targets, &mut self.oracle);
            self.monitor.handle(event.clone(), &mut ctx, tick)?;
            if event.time.as_micros() % 2_000_000 == 0 {
                let targets = ScrubTargets::new(&mut self.clock, &mut self.fel);
                if self.attached {
                    self.monitor
                        .capture_keyframe(
                            &mut self.scrubber,
                            &targets,
                            &mut self.oracle,
                            BTreeMap::new(),
                        )
                        .expect("capture");
                } else {
                    self.scrubber
                        .capture_keyframe_with_oracle(&targets, &mut self.oracle, BTreeMap::new())
                        .expect("capture");
                }
            }
        }
        Ok(())
    }

    fn scrub(&mut self, target: VirtualTime) -> Result<ScrubResult, Error> {
        let mut targets = ScrubTargets::new(&mut self.clock, &mut self.fel);
        self.monitor.scrub(
            &mut self.scrubber,
            target,
            &mut targets,
            &mut self.oracle,
            false,
            tick,
        )
    }

    fn violation(&self) -> String {
        format!("{:?}", self.monitor.monitor().first_violation())
    }

    fn reports(&self) -> String {
        format!("{:?}", self.monitor.finish().expect("reports"))
    }
}

/// Independent reference: the tick of the first spike, from the generator alone (one `next_f64` per tick).
fn first_spike(seed: u64) -> u64 {
    let mut generator = Xoshiro256StarStar::new(seed);
    let mut tick = 1;
    while generator.next_f64() >= P {
        tick += 1;
    }
    tick
}

#[test]
fn run_scrub_back_run_on_equals_an_unscrubbed_run() {
    let mut reference = SpikeRun::new(42);
    reference.run(secs(20)).unwrap();

    let mut scrubbed = SpikeRun::new(42);
    scrubbed.run(secs(13)).unwrap();
    // Restores the keyframe at 6 s and replays the tick at 7 s (through the monitored handler).
    let back = scrubbed.scrub(ms(7_500)).unwrap();
    assert_eq!(back.time, ms(7_500));
    assert_eq!(scrubbed.monitor.monitor().observation_count(), 7);
    scrubbed.run(secs(20)).unwrap();

    assert_eq!(scrubbed.monitor.monitor().observation_count(), 20);
    assert_eq!(scrubbed.reports(), reference.reports());
    assert_eq!(scrubbed.violation(), reference.violation());
    assert!(reference.monitor.monitor().first_violation().is_some());
    assert_eq!(scrubbed.oracle.log(), reference.oracle.log());
}

#[test]
fn a_violation_disappears_on_scrubbing_back_and_reappears() {
    // The first seed whose first spike comes between 4 s and 17 s, so a keyframe precedes it and the run goes on.
    let seed = (1..=1_000)
        .find(|s| (4..=17).contains(&first_spike(*s)))
        .expect("a seed");
    let spike = first_spike(seed);
    let mut run = SpikeRun::new(seed);
    run.run(secs(spike + 3)).unwrap();
    let (property, witness) = run.monitor.monitor().first_violation().expect("a spike");
    assert_eq!(property, "no spike");
    assert_eq!(
        (witness.time, witness.index),
        (secs(spike), spike as usize - 1)
    );
    assert_eq!(witness.choice_index, Some(spike as usize));
    let before = run.violation();

    // Half a second before the spike: the keyframe restored lies before it too.
    run.scrub(ms(spike * 1_000 - 500)).unwrap();
    assert!(run.monitor.monitor().first_violation().is_none());
    let no_spike = run.monitor.finish().unwrap().remove(0);
    assert!(no_spike.name == "no spike" && no_spike.verdict.is_satisfied());

    run.run(secs(spike + 3)).unwrap();
    assert_eq!(run.violation(), before);
}

#[test]
fn a_restore_the_monitor_kept_nothing_for_changes_nothing() {
    let mut run = SpikeRun::new(42);
    run.attached = false;
    run.run(secs(4)).unwrap();
    run.attached = true;
    let pending = run.fel.snapshot();
    let generator = run.oracle.base().clone();
    let error = run.scrub(secs(3)).unwrap_err();
    assert_eq!(
        error,
        DevsMonitorError::Monitor(TraceMonitorError::NoKeyframeState { at: secs(2) })
    );
    assert_eq!(run.clock.now(), secs(4));
    assert_eq!(run.fel.snapshot(), pending);
    assert_eq!(run.monitor.monitor().observation_count(), 4);
    assert_eq!(
        (run.oracle.base(), run.oracle.log().entries.len()),
        (&generator, 4)
    );
}

/// The wrapper with `stop_on_violation`: the first spike ends the run with `Stopped`, the witness in the monitor.
#[test]
fn the_wrapper_stops_the_run_at_the_first_violation() {
    let seed = 42;
    let spike = first_spike(seed);
    let mut run = SpikeRun::new(seed);
    let monitor = TraceMonitor::new(
        vec![SimProperty::at_most("no spike", 0.5, |x: &f64| *x)],
        Vec::new(),
        Vec::new(),
        true,
    )
    .unwrap();
    run.monitor = DevsTraceMonitor::new(monitor);
    let Err(DevsMonitorError::Stopped(stop)) = run.run(secs(20)) else {
        panic!("the run should stop at the spike");
    };
    assert_eq!(
        (stop.property.as_str(), stop.time),
        ("no spike", secs(spike))
    );
    assert_eq!(stop.index, spike as usize - 1);
    assert_eq!(run.clock.now(), secs(spike));
    assert_eq!(run.monitor.monitor().observation_count(), spike as usize);
}
