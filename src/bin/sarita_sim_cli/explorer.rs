// Copyright (c) 2026 the Sarita project authors

//! `bench-explorer`: runs per second of `ScheduleExplorer` on
//! the gate 1 model (request/acknowledge over a lossy DEVS mesh, 5 s, 26 choices) and the gate 6 model (hybrid
//! `MassSpringDamper` + `DiscretePID` over a lossy link, 3 s at 10 ms samples, 30 choices):
//! deviation-bounded (2 deviations, choice indices below 500) over every schedule, no minimisation. Swift measures
//! with 1 and 8 workers; the Rust explorer runs one schedule at a time, so there is one measurement per model.

use crate::CliError;
use crate::args::Args;
use crate::explorer_devs;
use crate::explorer_pid;
use crate::output::{Report, say, time};
use sarita_sim::{ExplorationReport, ExplorationStrategy, Scenario, ScheduleExplorer};
use serde_json::json;
use std::time::Duration;

pub const OPTIONS: &[&str] = &["max-deviations", "max-choice-index", "models"];

fn measure<S>(
    label: &str,
    explorer: &ScheduleExplorer,
    scenario: &mut S,
    json: bool,
) -> Result<(ExplorationReport, Duration), CliError>
where
    S: Scenario,
    S::Error: std::fmt::Display,
{
    let (report, elapsed) = time(|| explorer.explore(scenario));
    let report = report.map_err(CliError::failed)?;
    let rate = (report.runs as f64 / elapsed.as_secs_f64().max(1e-9)).round();
    say(
        json,
        format!(
            "  {label}, 1 worker(s): {} runs in {elapsed:?} → {rate} runs/s, {} failing schedules",
            report.runs,
            report.counterexamples.len()
        ),
    );
    Ok((report, elapsed))
}

pub fn run(args: &Args) -> Result<(), CliError> {
    let max_deviations = args.get("max-deviations", 2_usize)?;
    let max_choice_index = args.get("max-choice-index", 500_usize)?;
    let models = args.list("models", &["devs".to_owned(), "hybrid".to_owned()])?;
    let json = args.json;
    if let Some(other) = models
        .iter()
        .find(|m| !["devs", "hybrid"].contains(&m.as_str()))
    {
        return Err(CliError::Usage(format!("unknown model '{other}'")));
    }
    let strategy = ExplorationStrategy::DeviationBounded {
        max_deviations,
        max_choice_index,
    };
    let mut report = Report::default();
    report.workload("max_deviations", max_deviations);
    report.workload("max_choice_index", max_choice_index);
    report.workload("models", models.clone());
    report.workload("workers", 1);
    say(
        json,
        format!(
            "Schedule explorer benchmark: deviation-bounded (max {max_deviations} deviations, choice index < {max_choice_index}), every schedule, no minimisation"
        ),
    );
    for model in &models {
        let (label, seed) = match model.as_str() {
            "devs" => ("gate 1 request/ack (DEVS)", explorer_devs::SEED),
            _ => ("gate 6 networked PID (hybrid)", explorer_pid::SEED),
        };
        let mut explorer = ScheduleExplorer::new(strategy.clone(), seed);
        explorer.stop_at_first = false;
        explorer.minimise = false;
        let (result, elapsed) = match model.as_str() {
            "devs" => measure(label, &explorer, &mut explorer_devs::request_ack(), json)?,
            _ => measure(label, &explorer, &mut explorer_pid::networked_pid(), json)?,
        };
        let failing: Vec<usize> = result.counterexamples.iter().map(|c| c.schedule).collect();
        report.workload(&format!("seed_{model}"), seed);
        report.count(
            model,
            json!({
                "runs": result.runs,
                "failing_schedules": failing.len(),
                "failing_schedule_numbers": failing,
                "completed": result.completed,
                "max_choice_index_seen": result.max_choice_index_seen,
            }),
        );
        report.wall(model, elapsed);
    }
    if json {
        report.print_json("bench-explorer");
    }
    Ok(())
}
