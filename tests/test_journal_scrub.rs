// Copyright (c) 2026 the Sarita project authors

//! The timeline scrubber on a journalled store and on the store recovered from its journal (Swift
//! `testScrubberWithWALRecoveredStore`, extended): the recovered store equals the original, and scrubbing either
//! to any target restores and replays to the same state bit for bit (cpu with its integrals, pending events, clock,
//! generator). The journal also follows the scrub's `discard` and the keyframes captured after it.

#![cfg(feature = "journal")]

mod journal_support;
mod scrub_support;

use journal_support::TempDir;
use sarita_sim::checkpoint::JournalOptions;
use sarita_sim::{
    CheckpointStore, RngSnapshot, SimEvent, TimelineScrubber, WALSyncPolicy, Xoshiro256StarStar,
};
use scrub_support::{Model, handle, run, us};
use std::collections::BTreeMap;
use std::path::Path;

type Scrubber = TimelineScrubber<SimEvent>;
type Store = CheckpointStore<SimEvent>;

const ARRIVALS: [u64; 8] = [100, 200, 300, 400, 500, 600, 700, 800];
const KEYFRAMES: [u64; 4] = [0, 255, 455, 655];
const SEED: u64 = 7;

/// The original run to 900 µs with keyframes captured into a store journalled in `dir`.
fn original(dir: &Path) -> Scrubber {
    let mut store = Store::new(16).unwrap();
    let options = JournalOptions {
        sync_policy: WALSyncPolicy::Always,
        max_segment_bytes: 2_048,
    };
    store.attach_journal(dir, options).unwrap();
    let mut scrubber = Scrubber::with_store(store);
    scrubber.register_resource("cpu");
    let mut model = Model::arrivals(&ARRIVALS);
    let mut rng = Some(Xoshiro256StarStar::new(SEED));
    run(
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
    scrubber
}

type State = (
    String,
    Vec<(sarita_sim::VirtualTime, i32, u64, SimEvent)>,
    u64,
    RngSnapshot,
);

/// Scrubs a fresh model to `target` with `scrubber`; the state reached.
fn scrub(scrubber: &mut Scrubber, target: u64) -> State {
    let mut model = Model::arrivals(&ARRIVALS);
    let result = scrubber
        .scrub(us(target), &mut model.targets(), handle)
        .unwrap();
    let rng = RngSnapshot::of(result.rng.as_ref().unwrap());
    (
        model.cpu_state(),
        model.pending(),
        model.clock.now().ticks(),
        rng,
    )
}

#[test]
fn a_scrubber_restores_from_a_recovered_store() {
    let dir = TempDir::new("scrub");
    let mut live = original(dir.path());
    let (recovered, report) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(&recovered, live.store());
    assert_eq!(report.records, 1 + KEYFRAMES.len());
    assert!(report.segments > 1);
    let mut rebooted = Scrubber::with_store(recovered);
    rebooted.register_resource("cpu");
    for target in [0, 120, 255, 300, 455, 500, 655, 800, 900] {
        assert_eq!(
            scrub(&mut rebooted, target),
            scrub(&mut live, target),
            "scrub to {target}"
        );
    }
}

#[test]
fn the_journal_follows_discard_and_later_captures() {
    let dir = TempDir::new("scrub-discard");
    let mut live = original(dir.path());
    let mut model = Model::arrivals(&ARRIVALS);
    let result = live.scrub(us(300), &mut model.targets(), handle).unwrap();
    live.store_mut().try_discard(us(300)).unwrap();
    let mut rng = result.rng;
    run(
        &mut model,
        &mut rng,
        700,
        &[350, 600],
        &mut |targets, rng| {
            live.capture_keyframe(targets, rng.as_ref(), BTreeMap::new())
                .unwrap();
        },
    )
    .unwrap();
    live.store_mut().close_journal().unwrap();
    let (recovered, _) = Store::recover_journal(dir.path()).unwrap();
    assert_eq!(&recovered, live.store());
    let times: Vec<u64> = recovered
        .all()
        .map(|k| k.virtual_time.as_micros())
        .collect();
    assert_eq!(times, vec![0, 255, 350, 600]);
    let mut rebooted = Scrubber::with_store(recovered);
    rebooted.register_resource("cpu");
    for target in [100, 400, 650, 700] {
        assert_eq!(scrub(&mut rebooted, target), scrub(&mut live, target));
    }
}
