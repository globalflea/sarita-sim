// Copyright (c) 2026 the Sarita project authors

//! The `sarita-sim-cli` binary (feature `cli`), run through `std::process::Command` with `--json`: each
//! benchmark on a small fixed workload, its deterministic counts against independent references, two runs equal,
//! and Swift's exit codes.
//!
//! Provenance of the expected counts:
//! - mesh: packets `n·(n−1)·1000·s` and log entries (one choice per packet: drop rate 0.1 is a choice point and no
//!   partition exists) derived by reading the Swift benchmark; delivered recomputed here from the seeded
//!   generator by Swift's routing rule (one draw `u`, dropped when `u < 0.1`, else two draws for the jitter);
//!   replay complete and generator matching are what Swift prints for a correct replay.
//! - monitor: the trace rebuilt here as `MonitorBenchmark.trace` builds it, and the verdict of
//!   `□(trigger → ◇[≤5 s] response)` decided by brute force (derived by reading).
//! - explorer: Swift's documented values (`ExplorerProtocolGateTests.oneDeviationCompletes`: 27 runs;
//!   `ExplorerKernelGateTests.singleDropsAreHarmless`: 31 runs, 30 choices; `onlyConsecutiveDropsFail`: the 11
//!   consecutive pairs among packets 0…11); the 79 runs of that last search are derived (1 + 12 + C(12, 2)).
//! - hybrid: steps `duration / Δ`, events dispatched = events scheduled, final state equal to `simulate()`'s,
//!   derived by reading the Swift benchmark.

#![cfg(feature = "cli")]

use sarita_sim::Xoshiro256StarStar;
use serde_json::Value;
use std::collections::BTreeSet;
use std::process::Command;

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sarita-sim-cli"))
        .args(args)
        .output()
        .expect("the binary runs");
    let text = |b: Vec<u8>| String::from_utf8(b).expect("UTF-8");
    (
        out.status.code().expect("an exit code"),
        text(out.stdout),
        text(out.stderr),
    )
}

/// Runs a benchmark with `--json` twice; checks the deterministic fields agree and returns the first object.
fn bench(args: &[&str]) -> Value {
    let mut with_json = args.to_vec();
    with_json.push("--json");
    let run = || {
        let (code, stdout, stderr) = cli(&with_json);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert_eq!(stdout.lines().count(), 1, "one JSON object: {stdout}");
        serde_json::from_str::<Value>(&stdout).expect("JSON")
    };
    let (first, second) = (run(), run());
    for field in ["command", "workload", "counts"] {
        assert_eq!(first[field], second[field], "{field} differs between runs");
    }
    assert!(first["wall_ns"].is_object());
    first
}

#[test]
fn bench_mesh_counts() {
    let report = bench(&["bench-mesh", "--nodes", "3", "--seconds", "1"]);
    let counts = &report["counts"];
    let mut rng = Xoshiro256StarStar::new(42);
    let mut delivered = 0;
    for _ms in 0..1_000 {
        for _pair in 0..3 * 2 {
            if rng.next_f64() >= 0.1 {
                delivered += 1;
                rng.next_u64();
                rng.next_u64();
            }
        }
    }
    assert_eq!(counts["packets"], 6_000);
    assert_eq!(counts["log_entries"], 6_000);
    for key in [
        "delivered_plain",
        "delivered_generic",
        "delivered_recording",
        "delivered_replay",
    ] {
        assert_eq!(counts[key], delivered, "{key}");
    }
    assert_eq!(counts["replay_complete"], true);
    assert_eq!(counts["generator_matches"], true);
    assert_eq!(report["workload"]["seed"], 42);
}

/// The verdict of `□(trigger → ◇[≤5 s] response)` on Swift's synthetic trace, by brute force: a trigger at sample
/// `i` needs a response at a sample in `[i, i + 5000]`; a window that closes inside the trace without one is a
/// violation (the first such trigger is the witness); one still open at the end leaves the verdict open.
fn reference_verdict(count: u64, p: f64, seed: u64) -> (String, Option<u64>, u64) {
    let mut rng = Xoshiro256StarStar::new(seed);
    let mut pending = BTreeSet::new();
    let (mut triggers, mut responses) = (Vec::new(), BTreeSet::new());
    for i in 0..count {
        if rng.next_f64() < p {
            triggers.push(i);
            pending.insert(i + (rng.next_f64() * 6_000.0) as u64);
        }
        if pending.remove(&i) {
            responses.insert(i);
        }
    }
    let last = count - 1;
    let unanswered = |i: u64| responses.range(i..=i + 5_000).next().is_none();
    let violated = triggers
        .iter()
        .find(|&&i| i + 5_000 <= last && unanswered(i));
    let open = triggers.iter().any(|&i| i + 5_000 > last && unanswered(i));
    let kind = match (violated, open) {
        (Some(_), _) => "violated",
        (None, true) => "inconclusive",
        (None, false) => "satisfied",
    };
    (kind.to_owned(), violated.copied(), triggers.len() as u64)
}

#[test]
fn bench_monitor_counts() {
    let args = [
        "bench-monitor",
        "--samples",
        "10000,300000",
        "--densities",
        "sparse,dense",
    ];
    let report = bench(&args);
    let mut kinds = BTreeSet::new();
    for (label, p) in [("sparse", 2e-5), ("dense", 0.1)] {
        for count in [10_000, 300_000] {
            let entry = &report["counts"][format!("{label}_{count}")];
            let (kind, index, triggers) = reference_verdict(count, p, 42);
            assert_eq!(entry["verdict"], kind.as_str(), "{label} {count}");
            assert_eq!(entry["triggers"], triggers, "{label} {count}");
            if let Some(index) = index {
                assert_eq!(entry["index"], index, "{label} {count}");
                assert_eq!(entry["time_ns"], index * 1_000_000);
            }
            kinds.insert(kind);
        }
    }
    assert_eq!(
        kinds.len(),
        3,
        "the workload shows all three verdicts: {kinds:?}"
    );
}

#[test]
fn bench_explorer_counts() {
    let report = bench(&["bench-explorer", "--max-deviations", "1"]);
    let (devs, hybrid) = (&report["counts"]["devs"], &report["counts"]["hybrid"]);
    assert_eq!(
        (devs["runs"].as_u64(), devs["failing_schedules"].as_u64()),
        (Some(27), Some(0))
    );
    // The natural run makes 26 choices (indices 0…25); dropping the request adds the retry's: index 26.
    assert_eq!(
        (
            devs["completed"].as_bool(),
            devs["max_choice_index_seen"].as_u64()
        ),
        (Some(true), Some(26))
    );
    assert_eq!(
        (
            hybrid["runs"].as_u64(),
            hybrid["failing_schedules"].as_u64()
        ),
        (Some(31), Some(0))
    );
    assert_eq!(hybrid["max_choice_index_seen"], 29);

    let args = [
        "bench-explorer",
        "--models",
        "hybrid",
        "--max-choice-index",
        "12",
    ];
    let pairs = &bench(&args)["counts"]["hybrid"];
    assert_eq!(
        (pairs["runs"].as_u64(), pairs["failing_schedules"].as_u64()),
        (Some(79), Some(11))
    );
    assert_eq!(pairs["completed"], true);
}

#[test]
fn bench_hybrid_counts() {
    let report = bench(&["bench-hybrid", "--seconds", "1", "--events", "10,100"]);
    let counts = &report["counts"];
    assert_eq!(counts["steps"], 1_000);
    assert_eq!(counts["final_state_identical"], true);
    assert_eq!(counts["events_10"]["dispatched"], 10);
    assert_eq!(counts["events_100"]["dispatched"], 100);
    assert_ne!(
        counts["events_10"]["final_x1_bits"],
        counts["final_x1_bits"]
    );
    assert_eq!(report["workload"]["dt_us"], 1_000);
}

#[test]
fn text_output_has_swift_lines() {
    let (code, stdout, _) = cli(&["bench-mesh", "--nodes", "2", "--seconds", "1"]);
    assert_eq!(code, 0);
    assert!(
        stdout.starts_with(
            "Mesh benchmark: 2 nodes, all-to-all every 1 ms, 1 s virtual (2000 packets)"
        )
    );
    assert!(
        stdout.contains("complete: true, generator matches: true"),
        "{stdout}"
    );
}

#[test]
fn help_banner_and_exit_codes() {
    let (code, help, _) = cli(&["--help"]);
    assert_eq!(code, 0);
    for command in [
        "bench-mesh",
        "bench-monitor",
        "bench-explorer",
        "bench-hybrid",
    ] {
        assert!(help.contains(command), "{command} in --help");
    }
    let (code, banner, _) = cli(&[]);
    assert_eq!(code, 0);
    assert!(banner.starts_with("Sarita Sim CLI Engine v0.1.0"));
    let (code, _, stderr) = cli(&["no-such-command"]);
    assert_eq!(code, 0, "Swift prints the banner for an unknown command");
    assert!(stderr.contains("unknown command"));
    let (code, stdout, _) = cli(&["export-fixtures"]);
    assert_eq!(code, 1);
    assert!(stdout.starts_with("export-fixtures failed: "));
    for bad in [
        &["bench-mesh", "--nodes"][..],
        &["bench-mesh", "--nodes", "x"],
        &["bench-mesh", "--speed", "2"],
        &["bench-monitor", "--densities", "medium"],
        &["bench-hybrid", "--dt-us", "0"],
    ] {
        let (code, stdout, stderr) = cli(bad);
        assert_eq!((code, stdout.as_str()), (2, ""), "{bad:?}: {stderr}");
    }
}
