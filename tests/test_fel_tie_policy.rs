// Copyright (c) 2026 the Sarita project authors

//! A generic use of `FutureEventList`: a non-`SimEvent` payload with a caller-defined tie policy built from the
//! list's primitives (`next_due`, `at_head_time`, `take`, `pop_due`), modelled on Sarita Arena's rule (its
//! `Queue::reorderable_run` and `Engine::next_work`), showing the list can replace Arena's queue unchanged.
//! No Swift counterpart.

use sarita_sim::{
    ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint, EventId, ForcingOracle, FutureEventList,
    RecordingOracle, VirtualTime, Xoshiro256StarStar,
};

fn us(n: u64) -> VirtualTime {
    VirtualTime::from_micros(n).expect("in range")
}

fn tie(site: &str, arity: usize) -> ChoicePoint {
    ChoicePoint::new(ChoiceKind::TieBreak, site, arity)
}

/// An Arena-like payload: deadlines are not reorderable.
#[derive(Debug, Clone, PartialEq)]
enum Work {
    Message(&'static str),
    Deadline(&'static str),
}

/// Sarita Arena's rule built from the list's primitives: the run of reorderable work at the head time is a
/// `t=<µs>µs/n=<count>` choice; one item is taken, the rest stay for the next call.
fn next_work(
    fel: &mut FutureEventList<Work>,
    now: VirtualTime,
    oracle: &mut dyn ChoiceOracle,
) -> Result<Option<Work>, ChoiceError> {
    let Some(due) = fel.next_due().filter(|due| *due <= now) else {
        return Ok(None);
    };
    let run: Vec<EventId> = fel
        .at_head_time()
        .take_while(|e| matches!(e.payload, Work::Message(_)))
        .map(|e| e.id)
        .collect();
    if run.len() < 2 {
        return Ok(fel.pop_due(now).map(|e| e.payload));
    }
    let point = tie(
        &format!("t={}µs/n={}", due.as_micros(), run.len()),
        run.len(),
    );
    let k = oracle.choose(&point, 0)?;
    Ok(run.get(k).and_then(|id| fel.take(*id)).map(|e| e.payload))
}

#[test]
fn a_caller_defined_tie_policy_expresses_the_arena_rule() {
    let build = || {
        let mut fel = FutureEventList::new();
        for work in [
            Work::Message("A"),
            Work::Message("B"),
            Work::Message("C"),
            Work::Deadline("W"),
            Work::Message("D"),
        ] {
            fel.schedule(us(7), 0, work);
        }
        fel.schedule(us(9), 0, Work::Message("later"));
        fel
    };
    let names = |fel: &mut FutureEventList<Work>, oracle: &mut dyn ChoiceOracle| {
        let mut out = Vec::new();
        while let Some(work) = next_work(fel, us(7), oracle).expect("choice") {
            out.push(match work {
                Work::Message(n) | Work::Deadline(n) => n,
            });
        }
        out
    };
    let mut recording = RecordingOracle::seeded(1);
    assert_eq!(
        names(&mut build(), &mut recording),
        ["A", "B", "C", "W", "D"]
    );
    let sites: Vec<String> = recording
        .log()
        .entries
        .iter()
        .map(|e| e.point.site.clone())
        .collect();
    assert_eq!(sites, ["t=7µs/n=3", "t=7µs/n=2"]);

    let mut forcing = ForcingOracle::with_prefix(Xoshiro256StarStar::new(1), &[1, 1]);
    let mut fel = build();
    assert_eq!(names(&mut fel, &mut forcing), ["B", "C", "A", "W", "D"]);
    assert_eq!(fel.len(), 1, "the later item is not due");
}
