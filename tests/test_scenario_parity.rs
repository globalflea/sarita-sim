// Copyright (c) 2026 the Sarita project authors

//! The scenario interpreter against the hand-written Rust handlers, bit for bit: the falling ball, the PID with
//! `REF` events and the scrubbed-and-continued ball of `dynamics/tests/fixtures/hybrid_series.json` (whose
//! hand-written replays `parity_hybrid_series.rs` proves equal to Swift's recording), and the networked PID loop of
//! `hybrid_support`. Compared: every stored time and value (bits), the dispatched events (time, tag, description),
//! the run summary and the model's final time; for the recorded cases also the fixture's series and summary
//! directly.

#![cfg(feature = "scenario")]

mod hybrid_support;
#[allow(dead_code)]
mod parity_hybrid;
mod scenario_support;

use parity_hybrid::{EventTimes, Handler, ball_setup, pid_setup};
use sarita_sim::hybrid::sarita_sim_dynamics::{Solver, SolverKind};
use sarita_sim::hybrid::{HybridRunRequest, HybridRunSummary, HybridSimulation};
use sarita_sim::scenario::{RunOutcome, ScenarioRun};
use sarita_sim::{FutureEventList, SimulationClock, VirtualTime, Xoshiro256StarStar};
use scenario_support::{
    Recorded, ball_scenario, networked_pid_scenario, pid_events_scenario, record, run_of,
    run_to_end, same_bits,
};
use serde_json::Value;

const FIXTURE: &str = include_str!("../dynamics/tests/fixtures/hybrid_series.json");

fn cases() -> Vec<Value> {
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture");
    doc["cases"].as_array().expect("cases").clone()
}

fn hex(v: &Value) -> f64 {
    f64::from_bits(u64::from_str_radix(v.as_str().expect("hex"), 16).expect("hex"))
}

fn us(case: &Value, key: &str) -> VirtualTime {
    VirtualTime::from_micros(case[key].as_u64().expect("µs")).expect("time")
}

fn request_of(case: &Value) -> HybridRunRequest {
    let s = &case["solver"];
    let kind: SolverKind = s["kind"].as_str().expect("kind").parse().expect("solver");
    let solver = Solver::new(kind)
        .with_tolerances(hex(&s["absolute_error"]), hex(&s["relative_error"]))
        .with_dense_output(s["dense_output"].as_bool().expect("dense"));
    let mut r = HybridRunRequest::new(us(case, "until_us"), us(case, "sample_interval_us"))
        .with_solver(solver);
    if !case["keyframe_interval_us"].is_null() {
        r = r.with_keyframes(us(case, "keyframe_interval_us"));
    }
    r
}

/// The hand-written run of a case, recorded like [`record`].
fn hand_written(case: &Value, scrub: bool) -> (Recorded, HybridRunSummary, f64) {
    let name = case["name"].as_str().expect("name");
    let (mut hybrid, mut handler, systems) = match name {
        "pid_events" => pid_setup(),
        _ => ball_setup(name != "falling_ball"),
    }
    .expect("setup");
    let request = request_of(case);
    let mut oracle = Xoshiro256StarStar::new(0);
    let mut go = |h: &mut HybridSimulation, handler: &mut Handler| {
        let status = h
            .run(
                &request,
                &mut oracle,
                handler,
                Some(&mut EventTimes::default()),
            )
            .expect("run");
        *status.finished().expect("finished")
    };
    let mut summary = go(&mut hybrid, &mut handler);
    if scrub {
        let restore = us(case, "restored_at_us");
        hybrid
            .scrub(
                restore,
                None,
                &mut Xoshiro256StarStar::new(0),
                &mut handler,
                None,
            )
            .expect("scrub");
        handler.log.clear();
        summary = go(&mut hybrid, &mut handler);
    }
    let mut out = Recorded::default();
    let model = hybrid.simulation().model();
    for (system, id) in &systems {
        let store = model.results(*id).expect("store");
        out.time = store.times().to_vec();
        for n in store.store_names() {
            out.series.push((
                format!("{system}.{n}"),
                store.series(n).expect("series").to_vec(),
            ));
        }
    }
    out.events = handler
        .log
        .iter()
        .map(|e| (e.micros, e.tag.clone(), e.description.clone()))
        .collect();
    (out, summary, hybrid.simulation().time())
}

fn compare(what: &str, scenario: &Recorded, hand: &Recorded) -> Result<(), String> {
    same_bits(&format!("{what} time"), &scenario.time, &hand.time)?;
    let names = |r: &Recorded| r.series.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    if names(scenario) != names(hand) {
        return Err(format!(
            "{what}: stored {:?} vs {:?}",
            names(scenario),
            names(hand)
        ));
    }
    for ((n, a), (_, b)) in scenario.series.iter().zip(&hand.series) {
        same_bits(&format!("{what} {n}"), a, b)?;
    }
    if scenario.events != hand.events {
        return Err(format!(
            "{what}: events differ:\n{:?}\n{:?}",
            scenario.events, hand.events
        ));
    }
    Ok(())
}

/// The scenario's series equal the fixture's (Swift's recording) bit for bit.
fn compare_fixture(case: &Value, r: &Recorded) -> Result<(), String> {
    let doubles = |v: &Value| {
        v.as_array()
            .expect("array")
            .iter()
            .map(hex)
            .collect::<Vec<_>>()
    };
    same_bits("fixture time", &r.time, &doubles(&case["time"]))?;
    for (name, series) in &r.series {
        same_bits(
            &format!("fixture {name}"),
            series,
            &doubles(&case["variables"][name]),
        )?;
    }
    let tags: Vec<(i64, String)> = r.events.iter().map(|e| (e.0, e.1.clone())).collect();
    let swift: Vec<(i64, String)> = case["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|e| {
            (
                e["t_us"].as_i64().expect("t"),
                e["tag"].as_str().expect("tag").to_string(),
            )
        })
        .collect();
    if tags == swift {
        Ok(())
    } else {
        Err(format!("fixture events: {tags:?} vs {swift:?}"))
    }
}

fn scenario_case(case: &Value) -> (Recorded, HybridRunSummary, f64) {
    let name = case["name"].as_str().expect("name");
    let doc = match name {
        "pid_events" => pid_events_scenario(run_of(case)),
        _ => ball_scenario(run_of(case), name != "falling_ball"),
    };
    let mut run = ScenarioRun::from_json(&doc.to_string()).expect("scenario");
    // Slices of 37 steps: a run continued across calls equals an uninterrupted one.
    assert_eq!(run_to_end(&mut run, Some(37)), RunOutcome::Finished);
    if name == "keyframe_continued" {
        let target = us(case, "restored_at_us");
        while run.scrub(target, Some(50)).expect("scrub") == RunOutcome::Suspended {}
        assert_eq!(run.time(), target);
        run.drain_observations();
        assert_eq!(run_to_end(&mut run, None), RunOutcome::Finished);
    }
    let systems: Vec<&str> = if name == "pid_events" {
        vec!["pid", "plant"]
    } else {
        vec!["ball"]
    };
    let summary = *run.last_summary().expect("summary");
    let recorded = record(&mut run, &systems);
    (recorded, summary, run.hybrid().simulation().time())
}

#[test]
fn every_recorded_case_written_as_a_scenario_equals_the_hand_written_run_bit_for_bit()
-> Result<(), String> {
    for case in cases() {
        let name = case["name"].as_str().expect("name").to_string();
        let label = format!("{name} {}", case["solver"]["kind"]);
        let (scenario, s_summary, s_final) = scenario_case(&case);
        let (hand, h_summary, h_final) = hand_written(&case, name == "keyframe_continued");
        compare(&label, &scenario, &hand)?;
        if s_summary != h_summary {
            return Err(format!("{label}: summary {s_summary:?} vs {h_summary:?}"));
        }
        same_bits(&format!("{label} final time"), &[s_final], &[h_final])?;
        compare_fixture(&case, &scenario)?;
        same_bits(
            &format!("{label} fixture final time"),
            &[s_final],
            &[hex(&case["final_time"])],
        )?;
        let fixture_summary = &case["summary"];
        let counts = (
            s_summary.dispatched_events,
            s_summary.state_events,
            s_summary.keyframes,
        );
        let swift = (
            fixture_summary["dispatched_events"]
                .as_u64()
                .map(|n| n as usize),
            fixture_summary["state_events"].as_u64().map(|n| n as usize),
            fixture_summary["keyframes"].as_u64().map(|n| n as usize),
        );
        if (Some(counts.0), Some(counts.1), Some(counts.2)) != swift {
            return Err(format!(
                "{label}: summary counts {counts:?} vs Swift {swift:?}"
            ));
        }
        println!("{label}: scenario == hand-written == Swift, bit for bit");
    }
    Ok(())
}

#[test]
fn the_networked_pid_loop_as_a_scenario_equals_the_hand_written_handlers_bit_for_bit()
-> Result<(), String> {
    let mut run =
        ScenarioRun::from_json(&networked_pid_scenario().to_string()).map_err(|e| e.to_string())?;
    assert_eq!(run_to_end(&mut run, Some(5)), RunOutcome::Finished);
    let s_summary = *run.last_summary().expect("summary");
    let scenario = record(&mut run, &["pid", "plant"]);

    let (sim, plant, pid) = hybrid_support::pid_loop(false).map_err(|e| e.to_string())?;
    let mut hybrid = HybridSimulation::new(sim, SimulationClock::new(), FutureEventList::new());
    let mut handler = hybrid_support::pid_handlers(plant, pid);
    let request = HybridRunRequest::new(hybrid_support::secs(5), hybrid_support::ms(100));
    let mut log = parity_hybrid::EventTimes::default();
    let status = hybrid
        .run(
            &request,
            &mut hybrid_support::generator(),
            &mut handler,
            Some(&mut log),
        )
        .map_err(|e| format!("{e:?}"))?;
    let h_summary = *status.finished().expect("finished");
    assert_eq!(s_summary, h_summary);
    assert_eq!(
        s_summary.dispatched_events, 16,
        "PID updates at 0.3 s, 0.6 s, …, 4.8 s"
    );
    let model = hybrid.simulation().model();
    let (ps, ss) = (
        model.results(pid).expect("pid"),
        model.results(plant).expect("plant"),
    );
    same_bits("time", &scenario.time, ss.times())?;
    same_bits("pid time", ps.times(), ss.times())?;
    let get = |name: &str| {
        scenario
            .series
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| s.clone())
            .unwrap_or_default()
    };
    same_bits("plant.x1", &get("plant.x1"), ss.series("x1").expect("x1"))?;
    same_bits(
        "pid.outsig",
        &get("pid.outsig"),
        ps.series("outsig").expect("outsig"),
    )?;
    let event_us: Vec<i64> = scenario.events.iter().map(|e| e.0).collect();
    assert_eq!(event_us, log.micros, "the same events at the same times");
    assert!(scenario.events.iter().all(|e| e.1 == "ACTUATE"));
    same_bits(
        "final time",
        &[run.hybrid().simulation().time()],
        &[hybrid.simulation().time()],
    )
}
