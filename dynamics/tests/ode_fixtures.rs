// Copyright (c) 2026 the Sarita project authors

//! Replays every Swift-recorded step fixture in `tests/fixtures/` (format: `tests/fixtures/README.md`) and
//! compares attempts and observations bit for bit: 24 fixtures, 21 in full and the three of `D15_FIXTURES` up to `end`
//! (a missing, empty or reduced directory fails). The parser and comparison are checked on a fixture text rendered
//! in memory from a Rust run (never written to disk).

mod common;

use std::fmt::Write as _;
use std::path::Path;

use common::problems::{Recorder, Rhs};
use sarita_sim_dynamics::ode::{SolverWork, integrate};
use sarita_sim_dynamics::{Solver, SolverKind};

#[derive(Debug, Default)]
struct Fixture {
    problem: String,
    solver: String,
    dense: bool,
    span: [f64; 5], // start, end, dt, abs, rel
    x0: Vec<f64>,
    steps: Vec<(u64, u64, bool, Vec<u64>)>,
    observes: Vec<(u64, Vec<u64>)>,
    last: Option<Vec<u64>>,
    /// The observation at `end` and the final state are not compared (see `drop_overshoot`).
    d15: bool,
}

fn hex(s: &str) -> Result<u64, String> {
    if s.len() != 16 {
        return Err(format!("'{s}' is not 16 hex digits"));
    }
    u64::from_str_radix(s, 16).map_err(|e| format!("'{s}': {e}"))
}

fn hexes(fields: &[&str]) -> Result<Vec<u64>, String> {
    fields.iter().map(|f| hex(f)).collect()
}

fn parse(text: &str) -> Result<Fixture, String> {
    let mut f = Fixture::default();
    let mut version = false;
    for (n, line) in text.lines().enumerate() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some((&key, rest)) = fields.split_first() else {
            continue;
        };
        let at = |e: String| format!("line {}: {e}", n + 1);
        let one = || rest.first().copied().ok_or_else(|| at("missing value".into()));
        let value = || one().and_then(|v| hex(v).map(f64::from_bits).map_err(at));
        match key {
            k if k.starts_with('#') => {}
            "fixture" => version = one()? == "1",
            "problem" => f.problem = one()?.to_string(),
            "solver" => f.solver = one()?.to_string(),
            "dense" => f.dense = one()? == "true",
            "start" => f.span[0] = value()?,
            "end" => f.span[1] = value()?,
            "dt" => f.span[2] = value()?,
            "abs" => f.span[3] = value()?,
            "rel" => f.span[4] = value()?,
            "x0" => f.x0 = hexes(rest).map_err(at)?.into_iter().map(f64::from_bits).collect(),
            "step" if rest.len() >= 3 => {
                let accepted = match rest[2] {
                    "accepted" => true,
                    "rejected" => false,
                    other => return Err(at(format!("decision '{other}'"))),
                };
                f.steps.push((
                    hex(rest[0]).map_err(at)?,
                    hex(rest[1]).map_err(at)?,
                    accepted,
                    hexes(&rest[3..]).map_err(at)?,
                ));
            }
            "observe" if !rest.is_empty() => f
                .observes
                .push((hex(rest[0]).map_err(at)?, hexes(&rest[1..]).map_err(at)?)),
            "final" => f.last = Some(hexes(rest).map_err(at)?),
            other => return Err(at(format!("unknown record '{other}'"))),
        }
    }
    if version {
        Ok(f)
    } else {
        Err("missing 'fixture 1' header".into())
    }
}

fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// Swift's dense `dp5` keeps stepping past `end` towards the next grid point, and with a step
/// lying wholly past `end` its last observation (at `end`) and final state come from a clamped interpolation. For
/// such a fixture only the attempts that start before `end` and the observations before the one at `end` are
/// compared; returns how many Swift attempts were dropped (0: the fixture is compared in full). It also proves the
/// dropped observation is of this kind: Swift's sample at `end` is bit for bit the start state of its last accepted
/// step
/// (theta clamped to 0), which lies past `end`.
fn drop_overshoot(f: &mut Fixture) -> Result<usize, String> {
    let end = f.span[1];
    if f.solver != "dp5" || !f.dense {
        return Ok(0);
    }
    let keep = f
        .steps
        .iter()
        .position(|s| f64::from_bits(s.0) >= end - 1e-13)
        .unwrap_or(f.steps.len());
    let dropped = f.steps.len() - keep;
    if dropped > 0 {
        let accepted: Vec<_> = f.steps.iter().filter(|s| s.2).collect();
        let (last, before) = match accepted.as_slice() {
            [.., b, l] => (*l, *b),
            _ => return Err("D15 check: fewer than two accepted steps".into()),
        };
        let sample = f.observes.last().map(|o| &o.1);
        if f64::from_bits(last.0) < end || sample != Some(&before.3) {
            return Err(format!(
                "Swift's sample at end is not the clamped D15 value: {sample:x?}"
            ));
        }
        f.steps.truncate(keep);
        f.observes.pop();
        f.last = None;
        f.d15 = true;
    }
    Ok(dropped)
}

/// Replays `f` and returns the first difference, if any.
fn compare(f: &Fixture) -> Result<(), String> {
    let rhs = Rhs::from_name(&f.problem).ok_or_else(|| format!("unknown problem '{}'", f.problem))?;
    let kind: SolverKind = f.solver.parse().map_err(|e| format!("{e}"))?;
    let solver = Solver::new(kind)
        .with_tolerances(f.span[3], f.span[4])
        .with_dense_output(f.dense);
    let mut p = Recorder::new(rhs);
    let mut x = f.x0.clone();
    let [start, end, dt, ..] = f.span;
    integrate(&solver, &mut p, &mut x, start, end, dt, &mut SolverWork::default()).map_err(|e| format!("{e}"))?;
    let got: Vec<_> = p
        .attempts
        .iter()
        .map(|a| (a.0.to_bits(), a.1.to_bits(), a.3, bits(&a.4)))
        .collect();
    if let Some(i) = (0..got.len().max(f.steps.len())).find(|&i| got.get(i) != f.steps.get(i)) {
        return Err(format!("step {i}: Rust {:x?}, Swift {:x?}", got.get(i), f.steps.get(i)));
    }
    if !f.observes.is_empty() {
        let mut got: Vec<_> = p.observed.iter().map(|(t, x)| (t.to_bits(), bits(x))).collect();
        if f.d15 {
            got.truncate(f.observes.len()); // The observation at `end` is not comparable
        }
        if let Some(i) = (0..got.len().max(f.observes.len())).find(|&i| got.get(i) != f.observes.get(i)) {
            return Err(format!(
                "observation {i}: Rust {:x?}, Swift {:x?}",
                got.get(i),
                f.observes.get(i)
            ));
        }
    }
    match &f.last {
        Some(last) if *last != bits(&x) => Err(format!("final state: Rust {:x?}, Swift {last:x?}", bits(&x))),
        _ => Ok(()),
    }
}

/// Replays every `*.fixture` in `dir`; returns the names compared in full and those compared up to `end`.
fn replay_dir(dir: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "fixture"))
        .collect();
    files.sort();
    let (mut full, mut d15) = (Vec::new(), Vec::new());
    for path in &files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let at = |e: String| format!("{name}: {e}");
        let mut f = parse(&std::fs::read_to_string(path).map_err(|e| at(e.to_string()))?).map_err(at)?;
        let dropped = drop_overshoot(&mut f).map_err(at)?;
        compare(&f).map_err(at)?;
        println!("{name}: matches ({dropped} Swift attempt(s) past `end` not compared, D15)");
        if dropped > 0 { d15.push(name) } else { full.push(name) }
    }
    Ok((full, d15))
}

/// The fixtures compared up to `end` only; the other 21 of the 24 are compared in full.
const D15_FIXTURES: [&str; 3] = [
    "decay_dp5_dense_dt0.1.fixture",
    "harmonic_dp5_dense_dt0.7.fixture",
    "vanderpol_dp5_dense_dt0.7.fixture",
];

/// Checks a replay's split by name: 24 fixtures (3 problems x 4 set-ups x 2 steps), [`D15_FIXTURES`] up to `end`.
fn check_split(full: &[String], d15: &[String]) -> Result<(), String> {
    let all = ["decay", "harmonic", "vanderpol"].into_iter().flat_map(|p| {
        let solvers = ["ck54", "dp5_dense", "dp5_sparse", "rk4"].into_iter();
        solvers.flat_map(move |s| ["0.1", "0.7"].map(|dt| format!("{p}_{s}_dt{dt}.fixture")))
    });
    let expected: Vec<String> = all.filter(|n| !D15_FIXTURES.contains(&n.as_str())).collect();
    if expected.len() != 21 || full != expected || d15 != D15_FIXTURES {
        return Err(format!(
            "in full {full:?}, D15 {d15:?}; expected {expected:?}, {D15_FIXTURES:?}"
        ));
    }
    Ok(())
}

#[test]
fn every_swift_recorded_fixture_matches_bit_for_bit() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let (full, d15) = replay_dir(&dir)?;
    check_split(&full, &d15)
}

#[test]
fn an_empty_or_reduced_fixture_directory_fails() -> Result<(), String> {
    let empty = std::env::temp_dir().join(format!("ode-fixtures-empty-{}", std::process::id()));
    std::fs::create_dir_all(&empty).map_err(|e| e.to_string())?;
    let replayed = replay_dir(&empty);
    std::fs::remove_dir(&empty).map_err(|e| e.to_string())?;
    let (full, d15) = replayed?;
    assert!(check_split(&full, &d15).is_err(), "an empty directory passes");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let (full, d15) = replay_dir(&dir)?;
    assert!(check_split(&full[1..], &d15).is_err(), "a missing fixture passes");
    assert!(check_split(&full, &d15[1..]).is_err(), "a missing D15 fixture passes");
    let moved = [full.clone(), vec![d15[0].clone()]].concat();
    assert!(check_split(&moved, &d15[1..]).is_err(), "D15 one in full");
    let renamed = [vec!["other.fixture".to_owned()], full[1..].to_vec()].concat();
    assert!(check_split(&renamed, &d15).is_err(), "a renamed fixture passes");
    assert!(replay_dir(&dir.join("none")).is_err(), "a missing directory passes");
    Ok(())
}

/// Renders a Rust run in the fixture format (in memory only) so the parser and comparison are exercised.
fn render(rhs: Rhs, solver: Solver, x0: &[f64], start: f64, end: f64, dt: f64) -> Result<String, String> {
    let mut p = Recorder::new(rhs);
    let mut x = x0.to_vec();
    integrate(&solver, &mut p, &mut x, start, end, dt, &mut SolverWork::default()).map_err(|e| format!("{e}"))?;
    let h = |v: f64| format!("{:016x}", v.to_bits());
    let hs = |v: &[f64]| v.iter().map(|&x| h(x)).collect::<Vec<_>>().join(" ");
    let mut s = format!(
        "# rendered by the Rust test, not a Swift recording\nfixture 1\nproblem {}\n",
        rhs.name()
    );
    let _ = writeln!(s, "solver {}\ndense {}", solver.name(), solver.dense_output);
    let _ = writeln!(s, "start {}\nend {}\ndt {}", h(start), h(end), h(dt));
    let _ = writeln!(
        s,
        "abs {}\nrel {}\nx0 {}",
        h(solver.absolute_error),
        h(solver.relative_error),
        hs(x0)
    );
    for a in &p.attempts {
        let d = if a.3 { "accepted" } else { "rejected" };
        let _ = writeln!(s, "step {} {} {d} {}", h(a.0), h(a.1), hs(&a.4));
    }
    for (t, xo) in &p.observed {
        let _ = writeln!(s, "observe {} {}", h(*t), hs(xo));
    }
    let _ = writeln!(s, "final {}", hs(&x));
    Ok(s)
}

#[test]
fn parser_and_comparison_round_trip_and_detect_a_one_ulp_change() -> Result<(), String> {
    let cases = [
        (Rhs::Harmonic, Solver::rk4(), 0.25),
        (Rhs::Stiff, Solver::cash_karp(), 2.0),
        (Rhs::Decay, Solver::dormand_prince5(), 1.05),
        (Rhs::Harmonic, Solver::dormand_prince5().with_dense_output(false), 3.0),
    ];
    for (rhs, solver, end) in cases {
        let x0 = if rhs == Rhs::Decay { vec![1.0] } else { vec![1.0, -0.25] };
        let text = render(rhs, solver, &x0, 0.0, end, 0.1)?;
        let f = parse(&text)?;
        assert!(!f.steps.is_empty() && !f.observes.is_empty());
        compare(&f)?;
        let mut off = f;
        off.steps[0].3[0] ^= 1; // one ulp in the first proposed state
        assert!(
            compare(&off).is_err_and(|e| e.starts_with("step 0")),
            "a one-ulp change is detected"
        );
    }
    assert!(parse("problem decay\n").is_err(), "the version header is required");
    assert!(
        parse("fixture 1\nstep 0 1 accepted\n").is_err(),
        "short hex is rejected"
    );
    Ok(())
}
