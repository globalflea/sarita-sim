// Copyright (c) 2026 the Sarita project authors

//! `sarita-sim-cli` (feature `cli`): the four benchmarks of the Swift reference,
//! `bench-mesh`, `bench-monitor`, `bench-explorer` and `bench-hybrid`, each printing text like Swift's or, with
//! `--json`, one JSON object (workload, deterministic counts, wall times apart). Arguments are parsed by hand, as
//! Swift does.
//!
//! Exit codes as Swift's: 0 on success (also with no command or an unknown one, which print the banner), 1 when a
//! benchmark fails (`<command> failed: <error>` on stdout). Rust only: 2 for a bad option (Swift's benchmarks take
//! none). Swift's `export-fixtures*` commands are not ported: they fail with exit code 1.

mod args;
mod explorer;
mod explorer_devs;
mod explorer_pid;
mod hybrid;
mod mesh;
mod monitor;
mod output;

use args::Args;
use sarita_sim::SimulationClock;
use std::process::ExitCode;

/// Why a command did not finish.
#[derive(Debug)]
pub enum CliError {
    /// A bad option or value (exit code 2).
    Usage(String),
    /// The benchmark failed (exit code 1).
    Failed(String),
}

impl CliError {
    /// A benchmark failure from any displayable error.
    pub fn failed(error: impl std::fmt::Display) -> Self {
        Self::Failed(error.to_string())
    }
}

const HELP: &str = "\
sarita-sim-cli: the Sarita Sim benchmarks (Rust port of Swift's Sarita Sim CLI)

USAGE: sarita-sim-cli <command> [options] [--json]

COMMANDS
  bench-mesh       VirtualMesh routing with drops and jitter: plain generator, generic oracle,
                   RecordingOracle, ReplayOracle. Options: --nodes N (10) --seconds S (10) --seed N (42)
  bench-monitor    TraceEvaluator on response(trigger, response, within 5 s), one sample per ms, sparse and
                   dense traces. Options: --samples N[,N...] (10000,1000000) --densities sparse,dense --seed N (42)
  bench-explorer   ScheduleExplorer, deviation-bounded, every schedule, no minimisation, on the request/ack
                   (DEVS) and networked PID (hybrid) models. Options: --max-deviations N (2)
                   --max-choice-index N (500) --models devs,hybrid
  bench-hybrid     The hybrid bridge against simulate(): MassSpringDamper, RK4. Options: --seconds S (1000)
                   --dt-us N (1000) --events N[,N...] (1000,10000,100000)

OPTIONS
  --json           print one JSON object (workload, deterministic counts, wall times) instead of text
  -h, --help       print this help

EXIT CODES
  0 success; 1 the benchmark failed; 2 a bad option (Rust only)
";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = arguments.first().map(String::as_str) else {
        banner();
        return ExitCode::SUCCESS;
    };
    let rest = &arguments[1..];
    if rest.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let result = match command {
        "-h" | "--help" | "help" => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        "bench-mesh" => Args::parse(rest, mesh::OPTIONS).and_then(|a| mesh::run(&a)),
        "bench-monitor" => Args::parse(rest, monitor::OPTIONS).and_then(|a| monitor::run(&a)),
        "bench-explorer" => Args::parse(rest, explorer::OPTIONS).and_then(|a| explorer::run(&a)),
        "bench-hybrid" => Args::parse(rest, hybrid::OPTIONS).and_then(|a| hybrid::run(&a)),
        c if c.starts_with("export-fixtures") => Err(CliError::Failed(
            "not ported to Rust (the fixtures are recorded by Swift)".to_owned(),
        )),
        other => {
            eprintln!("unknown command '{other}' (see --help)");
            banner();
            return ExitCode::SUCCESS;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Failed(message)) => {
            println!("{command} failed: {message}");
            ExitCode::from(1)
        }
        Err(CliError::Usage(message)) => {
            eprintln!("{command}: {message} (see --help)");
            ExitCode::from(2)
        }
    }
}

/// Swift's output without a command.
fn banner() {
    println!("Sarita Sim CLI Engine v0.1.0");
    println!("Discrete Event Simulation & Virtual Transport Kernel");
    let clock = SimulationClock::new();
    println!("Master Virtual Clock initialized at: {}", clock.now());
}
