// Copyright (c) 2026 the Sarita project authors

//! Swift `HybridStopResumeTests` (TLC `HybridBoundaryLoop_StopMidInstant`): a stop that leaves work due at an
//! instant takes neither that instant's sample nor its keyframe, so a stopped-and-resumed run records what an
//! uninterrupted one does (`stopMidInstantThenResume` → `a_stop_mid_instant_then_resume_records_the_uninterrupted_run`).

#![cfg(feature = "hybrid")]

mod hybrid_support;

use hybrid_support::*;
use sarita_sim::hybrid::sarita_sim_dynamics::DynError;
use sarita_sim::hybrid::{HybridError, HybridRunRequest, HybridRunSummary};
use sarita_sim::{SimEvent, VirtualTime};

type Result<T> = std::result::Result<T, HybridError<DynError>>;

/// What `HybridStopResumeTests.record` compares.
#[derive(Debug, PartialEq)]
struct Recorded {
    time: Vec<f64>,
    u: Vec<f64>,
    x: Vec<u64>,
    keyframe_times: Vec<VirtualTime>,
    keyframe_pending: Vec<Vec<String>>,
}

/// Ramp sampled every 100 ms with keyframes every 300 ms. At 300 ms `STOP` runs first and (if `stop_at_300`)
/// stops the run once; `SET` runs second and sets `u = 2`.
fn record(stop_at_300: bool) -> Result<(Recorded, Vec<HybridRunSummary>)> {
    let (mut hybrid, ramp) = ramp_bridge(true);
    hybrid
        .fel_mut()
        .schedule(ms(300), 0, SimEvent::tagged("STOP"));
    hybrid
        .fel_mut()
        .schedule(ms(300), 1, SimEvent::tagged("SET"));
    let mut stop_pending = stop_at_300;
    let mut handler = on_event(|event: &Event, ctx| {
        if event.payload.tag == "STOP" && stop_pending {
            stop_pending = false;
            ctx.stop();
        }
        if event.payload.tag == "SET" {
            set_input(ctx.simulation_mut(), ramp, "u", 2.0)?;
        }
        Ok(())
    });
    let req = HybridRunRequest::new(secs(1), ms(100)).with_keyframes(ms(300));
    let mut summaries = Vec::new();
    loop {
        let summary = *hybrid
            .run(&req, &mut generator(), &mut handler, None)?
            .finished()
            .expect("finished");
        summaries.push(summary);
        if summary.reached >= secs(1) || summaries.len() >= 3 {
            break;
        }
    }
    let sim = hybrid.simulation();
    let keyframes: Vec<_> = hybrid.store().all().collect();
    let recorded = Recorded {
        time: times(sim, ramp),
        u: series(sim, ramp, "u"),
        x: series(sim, ramp, "x")
            .into_iter()
            .map(f64::to_bits)
            .collect(),
        keyframe_times: keyframes.iter().map(|k| k.virtual_time).collect(),
        keyframe_pending: keyframes
            .iter()
            .map(|k| {
                k.fel
                    .pending
                    .iter()
                    .map(|e| e.payload.tag.clone())
                    .collect()
            })
            .collect(),
    };
    Ok((recorded, summaries))
}

#[test]
fn a_stop_mid_instant_then_resume_records_the_uninterrupted_run() -> Result<()> {
    let (uninterrupted, single) = record(false)?;
    let (resumed, summaries) = record(true)?;
    assert_eq!(single.len(), 1);
    assert_eq!(summaries.len(), 2);
    assert!(summaries[0].stopped_by_handler);
    assert_eq!(summaries[0].reached, ms(300));
    assert_eq!(
        summaries[0].keyframes, 1,
        "only the one at 0: the one at 300 ms waits for the resume"
    );
    assert_eq!(
        uninterrupted.u,
        [0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0]
    );
    assert_eq!(uninterrupted.keyframe_times, [0, 300, 600, 900].map(ms));
    let pending: Vec<Vec<String>> = vec![vec!["STOP".into(), "SET".into()], vec![], vec![], vec![]];
    assert_eq!(uninterrupted.keyframe_pending, pending);
    assert_eq!(resumed, uninterrupted);
    Ok(())
}
