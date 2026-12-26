// Copyright (c) 2026 the Sarita project authors

//! Helpers of the pacer tests: a kernel target whose handler logs what it dispatches, and a manual pacer.

#![allow(dead_code)]

use sarita_sim::pacer::{EventListTarget, ManualWallClock, Pacer, PacingMode};
use sarita_sim::{FutureEventList, Scheduled, SimEvent, SimulationClock, VirtualTime};
use std::cell::RefCell;
use std::convert::Infallible;
use std::rc::Rc;
use std::time::Duration;

pub type Log = Rc<RefCell<Vec<(String, VirtualTime)>>>;
pub type Handler =
    Box<dyn FnMut(&Scheduled<SimEvent>, &mut FutureEventList<SimEvent>) -> Result<(), Infallible>>;
pub type Target = EventListTarget<SimulationClock, SimEvent, Handler>;

pub fn ms(n: u64) -> VirtualTime {
    VirtualTime::from_millis(n).unwrap()
}

pub fn wall_ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A kernel target on a fresh clock whose handler logs (tag, time).
pub fn target(clock: SimulationClock, events: &[(u64, &str)]) -> (Target, Log) {
    let log: Log = Rc::default();
    let sink = Rc::clone(&log);
    let handler: Handler = Box::new(move |e, _| {
        sink.borrow_mut().push((e.payload.tag.clone(), e.time));
        Ok(())
    });
    let mut fel = FutureEventList::new();
    for &(at, tag) in events {
        fel.schedule(ms(at), 0, SimEvent::tagged(tag));
    }
    (EventListTarget::new(clock, fel, handler), log)
}

pub fn tags(log: &Log) -> Vec<String> {
    log.borrow().iter().map(|(t, _)| t.clone()).collect()
}

pub fn manual(mode: PacingMode) -> Pacer<ManualWallClock> {
    Pacer::new(ManualWallClock::new(), mode).unwrap()
}
