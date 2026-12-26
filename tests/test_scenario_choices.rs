// Copyright (c) 2026 the Sarita project authors

//! Oracle choices as data: a ball whose kick strength is a Bernoulli choice and whose next kick delay is a uniform
//! choice among three, as a scenario and as a hand-written handler making the same oracle calls. Bit for bit equal,
//! deterministic for a seed, and different seeds take different branches.

#![cfg(feature = "scenario")]

#[allow(dead_code)]
mod parity_hybrid;
mod scenario_support;

use sarita_sim::hybrid::sarita_sim_dynamics::{DynError, SystemId};
use sarita_sim::hybrid::{HybridContext, HybridHandler, HybridRunRequest, STATE_EVENT_TAG};
use sarita_sim::scenario::{RunOutcome, ScenarioRun};
use sarita_sim::{ChoicePoint, Scheduled, SimEvent, VirtualTime, Xoshiro256StarStar};
use scenario_support::{Recorded, ball_scenario, record, run_to_end, same_bits, var};
use serde_json::json;

struct ChoiceBall {
    ball: SystemId,
    log: Vec<(i64, String, String)>,
}

fn err(e: impl ToString) -> DynError {
    DynError::InvalidConfiguration(e.to_string())
}

impl HybridHandler<DynError> for ChoiceBall {
    fn on_event(
        &mut self,
        event: &Scheduled<SimEvent>,
        ctx: &mut HybridContext<'_>,
    ) -> Result<(), DynError> {
        let micros = i64::try_from(event.time.as_micros()).map_err(err)?;
        self.log.push((
            micros,
            event.payload.tag.clone(),
            event.payload.description.clone(),
        ));
        let tag = event.payload.tag.as_str();
        if tag == STATE_EVENT_TAG {
            let d = ctx.simulation_mut().model_mut().leaf_mut(self.ball)?;
            let v = d.states.get_scalar("v")?;
            d.states.set_scalar("v", -0.8 * v)?;
            d.states.set_scalar("y", 0.0)?;
        } else if tag == "KICK" {
            let strong = ctx
                .choose_bernoulli(&ChoicePoint::custom("ball.kick.strong"), 0.7)
                .map_err(err)?;
            let d = ctx.simulation_mut().model_mut().leaf_mut(self.ball)?;
            let v = d.states.get_scalar("v")?;
            d.states
                .set_scalar("v", if strong { v + 2.0 } else { v + 0.5 })?;
            let draw = ctx.oracle().generator().next_f64();
            let natural = ((draw * 3.0) as usize).min(2);
            let k = ctx
                .choose(
                    &ChoicePoint::custom_with_arity("ball.kick.delay", 3),
                    natural,
                )
                .map_err(err)?;
            let delay = VirtualTime::from_micros([300_000, 450_000, 600_000][k]).map_err(err)?;
            ctx.schedule_tag(delay, "KICK");
        }
        Ok(())
    }
}

fn scenario(seed: u64) -> String {
    let run = json!({ "until_us": 4000000, "sample_interval_us": 10000, "seed": seed });
    let mut doc = ball_scenario(run, true);
    let set_v = |k: f64| {
        json!({ "set": { "target": { "system": "ball", "name": "v" },
                                          "value": { "add": [var("ball", "v"), { "const": k }] } } })
    };
    let schedule = |us: u64| vec![json!({ "schedule": { "tag": "KICK", "delay_us": us } })];
    doc["on_event"]["KICK"] = json!([
        { "bernoulli": { "site": "ball.kick.strong", "p": { "const": 0.7 }, "then": [set_v(2.0)], "else": [set_v(0.5)] } },
        { "uniform": { "site": "ball.kick.delay", "branches": [schedule(300000), schedule(450000), schedule(600000)] } }
    ]);
    doc.to_string()
}

fn by_scenario(seed: u64) -> Recorded {
    let mut run = ScenarioRun::from_json(&scenario(seed)).expect("scenario");
    assert_eq!(run_to_end(&mut run, Some(23)), RunOutcome::Finished);
    record(&mut run, &["ball"])
}

fn by_hand(seed: u64) -> Recorded {
    let (mut hybrid, _, systems) = parity_hybrid::ball_setup(true).expect("setup");
    let mut handler = ChoiceBall {
        ball: systems[0].1,
        log: Vec::new(),
    };
    let request = HybridRunRequest::new(
        VirtualTime::from_secs(4).expect("4 s"),
        VirtualTime::from_millis(10).expect("10 ms"),
    );
    let status = hybrid
        .run(
            &request,
            &mut Xoshiro256StarStar::new(seed),
            &mut handler,
            None,
        )
        .expect("run");
    assert!(status.finished().is_some());
    let store = hybrid
        .simulation()
        .model()
        .results(systems[0].1)
        .expect("store");
    Recorded {
        time: store.times().to_vec(),
        series: store
            .store_names()
            .map(|n| {
                (
                    format!("ball.{n}"),
                    store.series(n).expect("series").to_vec(),
                )
            })
            .collect(),
        events: handler.log,
    }
}

fn same(a: &Recorded, b: &Recorded) -> Result<(), String> {
    same_bits("time", &a.time, &b.time)?;
    for ((n, x), (m, y)) in a.series.iter().zip(&b.series) {
        if n != m {
            return Err(format!("{n} vs {m}"));
        }
        same_bits(n, x, y)?;
    }
    if a.events == b.events {
        Ok(())
    } else {
        Err(format!("events {:?} vs {:?}", a.events, b.events))
    }
}

#[test]
fn bernoulli_and_uniform_choices_equal_the_hand_written_oracle_calls_bit_for_bit()
-> Result<(), String> {
    let mut delays = std::collections::BTreeSet::new();
    for seed in [1, 3, 42] {
        let (s, h) = (by_scenario(seed), by_hand(seed));
        same(&s, &h).map_err(|e| format!("seed {seed}: {e}"))?;
        let kicks: Vec<i64> = s
            .events
            .iter()
            .filter(|e| e.1 == "KICK")
            .map(|e| e.0)
            .collect();
        delays.extend(kicks.windows(2).map(|w| w[1] - w[0]));
    }
    assert_eq!(
        delays.into_iter().collect::<Vec<_>>(),
        vec![300_000, 450_000, 600_000],
        "every branch taken"
    );
    Ok(())
}

#[test]
fn a_scenario_run_twice_with_one_seed_is_identical_and_another_seed_differs() -> Result<(), String>
{
    same(&by_scenario(9), &by_scenario(9))?;
    assert!(
        same(&by_scenario(9), &by_scenario(10)).is_err(),
        "seeds 9 and 10 take different branches"
    );
    Ok(())
}
