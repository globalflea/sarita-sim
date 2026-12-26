// Copyright (c) 2026 the Sarita project authors

//! Replaying a `hybrid_series` case as Swift's exporter ran it, and comparing the
//! replay with Swift's recording, for `parity_hybrid_series.rs`.

use super::read::{Res, doubles, field, hex, int, request_of, same, same_bits, time_us};
use crate::parity_hybrid::{EventTimes, Handler, Logged, ball_setup, pid_setup};
use sarita_sim::Xoshiro256StarStar;
use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::trace::HybridLoopTraceRecord;
use sarita_sim::hybrid::{
    HybridError, HybridRunRequest, HybridRunStatus, HybridRunSummary, HybridSimulation,
    STATE_EVENT_TAG,
};
use serde_json::Value;

/// What a Rust replay of a case recorded, in the fixture's terms.
pub struct Recorded {
    pub time: Vec<f64>,
    pub variables: Vec<(String, Vec<f64>)>,
    pub boundaries: Vec<i64>,
    pub events: Vec<Logged>,
    pub summary: HybridRunSummary,
    pub final_time: f64,
}

struct Run {
    hybrid: HybridSimulation,
    handler: Handler,
    systems: Vec<(String, SystemId)>,
    oracle: Xoshiro256StarStar,
    request: HybridRunRequest,
}

fn err(e: HybridError<DynError>) -> String {
    format!("{e:?}")
}

impl Run {
    fn new(case: &Value, name: &str) -> Res<Self> {
        let (hybrid, handler, systems) = match name {
            "falling_ball" => ball_setup(false),
            "pid_events" => pid_setup(),
            "keyframe_uninterrupted" | "keyframe_continued" => ball_setup(true),
            other => return Err(format!("unknown case '{other}'")),
        }
        .map_err(|e| e.to_string())?;
        Ok(Self {
            hybrid,
            handler,
            systems,
            // No case draws: the oracle is never consulted (Swift's runs have none).
            oracle: Xoshiro256StarStar::new(0),
            request: request_of(case)?,
        })
    }

    fn run(&mut self, observer: &mut EventTimes) -> Res<HybridRunSummary> {
        let status = self
            .hybrid
            .run(
                &self.request,
                &mut self.oracle,
                &mut self.handler,
                Some(observer),
            )
            .map_err(err)?;
        match status {
            HybridRunStatus::Finished(s) => Ok(s),
            other => Err(format!("run did not finish: {other:?}")),
        }
    }

    /// The exporter's `record`: fresh boundary and event logs, `body`, then the stored series of every system.
    fn record(&mut self, start: i64) -> Res<Recorded> {
        self.hybrid.start_loop_trace();
        self.handler.log.clear();
        let mut observer = EventTimes::default();
        let summary = self.run(&mut observer)?;
        let mut boundaries = vec![start];
        boundaries.extend(
            self.hybrid
                .take_loop_trace()
                .into_iter()
                .filter_map(|r| match r {
                    HybridLoopTraceRecord::Integrate { stop, .. } => Some(stop),
                    _ => None,
                }),
        );
        // The handler's log and the observer's event points are the same dispatches.
        let logged: Vec<i64> = self.handler.log.iter().map(|e| e.micros).collect();
        same("event observations", &observer.micros, &logged)?;
        let model = self.hybrid.simulation().model();
        let mut time: Option<Vec<f64>> = None;
        let mut variables = Vec::new();
        for (system, id) in &self.systems {
            let store = model.results(*id).map_err(|e| e.to_string())?;
            if let Some(t) = &time {
                same_bits(&format!("{system} time history"), store.times(), t)?;
            }
            time = Some(store.times().to_vec());
            for name in store.store_names() {
                let series = store.series(name).map_err(|e| e.to_string())?.to_vec();
                variables.push((format!("{system}.{name}"), series));
            }
        }
        Ok(Recorded {
            time: time.unwrap_or_default(),
            variables,
            boundaries,
            events: self.handler.log.clone(),
            summary,
            final_time: self.hybrid.simulation().time(),
        })
    }
}

/// Replays one case as the exporter ran it.
pub fn replay(case: &Value) -> Res<Recorded> {
    let name = field(case, "name")?.as_str().ok_or("name")?;
    let mut run = Run::new(case, name)?;
    if name != "keyframe_continued" {
        return run.record(0);
    }
    let restore = time_us(case, "restored_at_us")?;
    run.run(&mut EventTimes::default())?;
    let status = run
        .hybrid
        .scrub(restore, None, &mut run.oracle, &mut run.handler, None)
        .map_err(err)?;
    if status.finished().is_none() {
        return Err(format!("scrub did not finish: {status:?}"));
    }
    same("clock after the scrub", &run.hybrid.clock().now(), &restore)?;
    run.record(i64::try_from(restore.as_micros()).map_err(|e| e.to_string())?)
}

/// Compares a replay with the case Swift recorded; the first difference is the error.
pub fn compare(case: &Value, rust: &Recorded) -> Res<()> {
    same_bits("time", &rust.time, &doubles(field(case, "time")?)?)?;
    let order: Vec<&str> = rust.variables.iter().map(|(n, _)| n.as_str()).collect();
    let swift_order: Vec<&str> = field(case, "variable_order")?
        .as_array()
        .ok_or("variable_order")?
        .iter()
        .map(|v| v.as_str().ok_or_else(|| "name".to_string()))
        .collect::<Res<_>>()?;
    same("variable order", &order, &swift_order)?;
    let vars = field(case, "variables")?;
    let swift_names = vars.as_object().ok_or("variables")?.len();
    same("number of stored variables", &order.len(), &swift_names)?;
    for (name, series) in &rust.variables {
        same_bits(name, series, &doubles(field(vars, name)?)?)?;
    }
    let swift_bounds: Vec<i64> = field(case, "boundaries_us")?
        .as_array()
        .ok_or("boundaries_us")?
        .iter()
        .map(int)
        .collect::<Res<_>>()?;
    same("boundaries_us", &rust.boundaries, &swift_bounds)?;
    let events: Vec<(i64, String)> = rust
        .events
        .iter()
        .map(|e| (e.micros, e.tag.clone()))
        .collect();
    let swift_events: Vec<(i64, String)> = field(case, "events")?
        .as_array()
        .ok_or("events")?
        .iter()
        .map(|e| {
            let tag = field(e, "tag")?.as_str().ok_or("tag")?.to_string();
            Ok((int(field(e, "t_us")?)?, tag))
        })
        .collect::<Res<_>>()?;
    same("events", &events, &swift_events)?;
    let state_events: Vec<(i64, String)> = rust
        .events
        .iter()
        .filter(|e| e.tag == STATE_EVENT_TAG)
        .map(|e| (e.micros, e.description.clone()))
        .collect();
    let swift_state: Vec<(i64, String)> = field(case, "state_events")?
        .as_array()
        .ok_or("state_events")?
        .iter()
        .map(|e| {
            let source = field(e, "source")?.as_str().ok_or("source")?.to_string();
            Ok((int(field(e, "t_us")?)?, source))
        })
        .collect::<Res<_>>()?;
    same("state_events", &state_events, &swift_state)?;
    let s = field(case, "summary")?;
    let summary = &rust.summary;
    let reached = i64::try_from(summary.reached.as_micros()).map_err(|e| e.to_string())?;
    same(
        "summary.reached_us",
        &reached,
        &int(field(s, "reached_us")?)?,
    )?;
    let count = |key: &str| -> Res<usize> {
        usize::try_from(int(field(s, key)?)?).map_err(|e| e.to_string())
    };
    same(
        "summary.dispatched_events",
        &summary.dispatched_events,
        &count("dispatched_events")?,
    )?;
    same(
        "summary.state_events",
        &summary.state_events,
        &count("state_events")?,
    )?;
    same(
        "summary.keyframes",
        &summary.keyframes,
        &count("keyframes")?,
    )?;
    same(
        "summary stopped",
        &(summary.stopped_by_handler, summary.stopped_by_observer),
        &(false, false),
    )?;
    same_bits(
        "final_time",
        &[rust.final_time],
        &[hex(field(case, "final_time")?)?],
    )
}
