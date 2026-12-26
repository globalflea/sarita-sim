// Copyright (c) 2026 the Sarita project authors

//! Seeded random driver for `TracingFel` (port of the Swift `FutureEventListTraceDriver`): schedules with times
//! and priorities from small sets (so ties are common), cancels of all four kinds, peeks and pops (both also on an
//! empty list, via two drains), and one snapshot and one later restore from it. Same seed, same calls, same trace.

use super::{Record, TracingFel};
use sarita_sim::{EventId, FutureEventListSnapshot, SimEvent, VirtualTime, Xoshiro256StarStar};

/// Microseconds.
const TIMES: [u64; 6] = [1_000, 2_000, 3_000, 4_000, 5_000, 6_000];
const PRIORITIES: [i32; 2] = [0, 1];

/// What a driven trace contains (Swift `FutureEventListTraceCoverage`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Pops that left a pending event with the same (time, priority).
    pub tied_pops: usize,
    pub cancel_pending: usize,
    /// Popped, or lost by the restore.
    pub cancel_fired: usize,
    pub cancel_cancelled: usize,
    pub cancel_unknown: usize,
    pub empty_peeks: usize,
    pub empty_pops: usize,
    pub snapshots: usize,
    pub restores: usize,
    /// Cancels whose result differed from `true` exactly for a pending event.
    pub unexpected_cancel_results: usize,
}

/// The driver's own view: events by state, in scheduling order.
#[derive(Debug, Clone, Default)]
struct Shadow {
    pending: Vec<(EventId, VirtualTime, i32)>,
    fired: Vec<EventId>,
    cancelled: Vec<EventId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CancelKind {
    Pending,
    Fired,
    Cancelled,
    Unknown,
}

const CANCEL_KINDS: [CancelKind; 4] = [
    CancelKind::Pending,
    CancelKind::Fired,
    CancelKind::Cancelled,
    CancelKind::Unknown,
];

/// A uniform integer in `0..n` (0 if `n` is 0).
fn below(n: usize, rng: &mut Xoshiro256StarStar) -> usize {
    if n == 0 {
        0
    } else {
        (rng.next_u64() % n as u64) as usize
    }
}

struct Run {
    rng: Xoshiro256StarStar,
    fel: TracingFel,
    shadow: Shadow,
    coverage: Coverage,
}

/// Runs `operations` steps from `seed`; returns the records and what they cover.
pub fn run(seed: u64, operations: usize) -> (Vec<Record>, Coverage) {
    let mut rng = Xoshiro256StarStar::new(seed);
    let snapshot_at = operations / 4 + below(operations / 4, &mut rng);
    let restore_at = operations * 3 / 5 + below(operations * 3 / 10, &mut rng);
    let drains_at = [operations / 6, operations * 5 / 6];
    let mut r = Run {
        rng,
        fel: TracingFel::default(),
        shadow: Shadow::default(),
        coverage: Coverage::default(),
    };
    let mut saved: Option<(FutureEventListSnapshot<SimEvent>, Shadow)> = None;
    for step in 1..=operations {
        if drains_at.contains(&step) {
            while r.pop() {}
            r.peek();
        }
        if step == snapshot_at {
            saved = Some((r.fel.snapshot(), r.shadow.clone()));
            r.coverage.snapshots += 1;
        } else if step == restore_at && saved.is_some() {
            let (snapshot, saved_shadow) = saved.clone().expect("checked");
            r.fel.restore(&snapshot).expect("the latest snapshot");
            let lost: Vec<EventId> = r
                .shadow
                .pending
                .iter()
                .map(|e| e.0)
                .filter(|id| !saved_shadow.pending.iter().any(|e| e.0 == *id))
                .collect();
            r.shadow = saved_shadow;
            r.shadow.fired.extend(lost);
            r.coverage.restores += 1;
        } else {
            let roll = r.rng.next_f64();
            if roll < 0.35 {
                let t = TIMES[below(TIMES.len(), &mut r.rng)];
                let p = PRIORITIES[below(PRIORITIES.len(), &mut r.rng)];
                let time = VirtualTime::from_micros(t).expect("small");
                let id = r
                    .fel
                    .schedule(time, p, "trace")
                    .expect("whole microseconds");
                r.shadow.pending.push((id, time, p));
            } else if roll < 0.60 {
                r.pop();
            } else if roll < 0.75 {
                r.peek();
            } else {
                r.cancel();
            }
        }
    }
    (r.fel.records, r.coverage)
}

impl Run {
    /// Pops once; `false` on an empty list.
    fn pop(&mut self) -> bool {
        let Some(event) = self.fel.pop() else {
            self.coverage.empty_pops += 1;
            return false;
        };
        self.shadow.pending.retain(|e| e.0 != event.id);
        self.shadow.fired.push(event.id);
        if self
            .shadow
            .pending
            .iter()
            .any(|e| e.1 == event.time && e.2 == event.priority)
        {
            self.coverage.tied_pops += 1;
        }
        true
    }

    fn peek(&mut self) {
        if self.fel.peek().is_none() {
            self.coverage.empty_peeks += 1;
        }
    }

    fn cancel(&mut self) {
        let rng = &mut self.rng;
        let mut kind = CANCEL_KINDS[below(CANCEL_KINDS.len(), rng)];
        let shadow = &mut self.shadow;
        let id = match kind {
            CancelKind::Pending if !shadow.pending.is_empty() => {
                let id = shadow.pending.remove(below(shadow.pending.len(), rng)).0;
                shadow.cancelled.push(id);
                id
            }
            CancelKind::Fired if !shadow.fired.is_empty() => {
                shadow.fired[below(shadow.fired.len(), rng)]
            }
            CancelKind::Cancelled if !shadow.cancelled.is_empty() => {
                shadow.cancelled[below(shadow.cancelled.len(), rng)]
            }
            _ => {
                kind = CancelKind::Unknown;
                unknown_id(rng)
            }
        };
        let res = self.fel.cancel(id);
        if res != (kind == CancelKind::Pending) {
            self.coverage.unexpected_cancel_results += 1;
        }
        match kind {
            CancelKind::Pending => self.coverage.cancel_pending += 1,
            CancelKind::Fired => self.coverage.cancel_fired += 1,
            CancelKind::Cancelled => self.coverage.cancel_cancelled += 1,
            CancelKind::Unknown => self.coverage.cancel_unknown += 1,
        }
    }
}

/// An id the list never issued, from two generator words (as the Swift driver draws two for its UUID): the top
/// bit set puts it past any id a list can reach.
fn unknown_id(rng: &mut Xoshiro256StarStar) -> EventId {
    let a = rng.next_u64();
    let _b = rng.next_u64();
    EventId::from_raw(a | (1 << 63))
}
