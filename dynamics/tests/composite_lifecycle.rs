// Copyright (c) 2026 the Sarita project authors

//! Composite lifecycle order: hooks
//! run child by child in insertion order, through nested composites, and `pre_sim` runs once per leaf per
//! simulation, also for children of a composite on the first run.

use sarita_sim_dynamics::{DynError, Dynamics, LeafData, LeafSystem, Model, Simulation, Solver, SystemId};

/// Logs every hook with its tag; read back by downcast.
struct Logger {
    tag: &'static str,
    log: Vec<String>,
}

impl Logger {
    fn build(tag: &'static str, d: &mut LeafData) -> Self {
        d.state("x", "dx", 0.0, "");
        Self { tag, log: Vec::new() }
    }
    fn note(&mut self, hook: &str) {
        self.log.push(format!("{hook} {}", self.tag));
    }
}

impl Dynamics for Logger {
    fn type_name(&self) -> &str {
        "Logger"
    }
    fn pre_sim(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.note("pre_sim");
        Ok(())
    }
    fn pre_step(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.note("pre_step");
        Ok(())
    }
    fn do_step(&mut self, _d: &mut LeafData, _t: f64) -> Result<(), DynError> {
        self.note("do_step");
        Ok(())
    }
    fn post_step(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.note("post_step");
        Ok(())
    }
    fn finally(&mut self, _d: &mut LeafData) -> Result<(), DynError> {
        self.note("finally");
        Ok(())
    }
}

fn logger(m: &mut Model, tag: &'static str) -> SystemId {
    m.insert_leaf(LeafSystem::new(|d| Logger::build(tag, d)))
}

#[test]
fn hooks_run_in_child_order_and_pre_sim_once() -> Result<(), DynError> {
    let mut sim = Simulation::new();
    let m = sim.model_mut();
    let (outer, inner) = (m.insert_composite(), m.insert_composite());
    let (a, b, c) = (logger(m, "a"), logger(m, "b"), logger(m, "c"));
    m.add_subsystem(inner, b, "b")?;
    m.add_subsystem(inner, c, "c")?;
    m.add_subsystem(outer, a, "a")?;
    m.add_subsystem(outer, inner, "inner")?;
    m.add_root(outer, None)?;
    sim.simulate(0.1, 0.1, Solver::rk4())?;
    sim.simulate(0.1, 0.1, Solver::rk4())?;

    let log = |id| -> Result<Vec<String>, DynError> { Ok(sim.model().behaviour::<Logger>(id)?.log.clone()) };
    for (id, tag) in [(a, "a"), (b, "b"), (c, "c")] {
        let l = log(id)?;
        assert_eq!(l.iter().filter(|e| e.starts_with("pre_sim")).count(), 1, "{tag}: {l:?}");
        assert_eq!(l.first().map(String::as_str), Some(format!("pre_sim {tag}").as_str()));
        assert_eq!(l.iter().filter(|e| e.starts_with("finally")).count(), 2, "{tag}");
    }
    // One RK4 step from 0 to 0.1 observes t = 0 and t = 0.1; every observation and evaluation runs each child in
    // order, so the three logs line up entry by entry.
    let (la, lb, lc) = (log(a)?, log(b)?, log(c)?);
    assert_eq!(la.len(), lb.len());
    assert_eq!(lb.len(), lc.len());
    for ((ea, eb), ec) in la.iter().zip(&lb).zip(&lc) {
        let hook = |e: &str| e.split(' ').next().map(str::to_string);
        assert_eq!(hook(ea), hook(eb));
        assert_eq!(hook(eb), hook(ec));
    }
    let evaluations = la.iter().filter(|e| e.starts_with("do_step")).count();
    assert_eq!(
        evaluations,
        2 * (1 + 4 + 1),
        "per run: the observation at t0, four stages, the one at t0 + h"
    );
    Ok(())
}
