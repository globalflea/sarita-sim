// Copyright (c) 2026 the Sarita project authors

//! The two-caller scrub-trace scenarios of Swift `HybridScrubRecordedTwoCallerTests` and the fixture scenarios of
//! `HybridScrubTraceFidelityTests`, on a ramp host (`u = 1`, `x` stored). Swift's second caller acts while the first
//! caller's run or scrub is suspended at an `await`; here the first caller's calls run in slices (no budget for the
//! first, then one step each) and the second caller acts between two slices, right after the keyframe or the sample
//! that triggers it. Modules and outcomes: see `test_hybrid_scrub_trace.rs`.
//!
//! | Swift test | Rust test (module) |
//! | :--- | :--- |
//! | `HybridScrubRecordedTwoCallerTests.secondCaller` | `second_caller` (`rs_scrub_second_caller`) |
//! | `HybridScrubRecordedTwoCallerTests.beforeRun` | `before_run` (`rs_scrub_before_run`) |
//! | `HybridScrubTraceFidelityTests.nominal` | `fixture_nominal` (`rs_fixture_nominal`, equals the hand-made `nominal`) |
//! | `HybridScrubTraceFidelityTests.twoCallers` | `fixture_two_callers` (`rs_fixture_two_callers`, equals `two_callers`) |

#![cfg(feature = "hybrid")]

mod hybrid_loop_trace;
mod hybrid_scrub_trace;
mod hybrid_support;
mod trace_files;

use hybrid_scrub_trace::host::{Error, Host, SecondCall, emit_host};
use hybrid_support::*;
use sarita_sim::ScrubError;

type Result<T> = std::result::Result<T, Error>;

fn note(text: &str) -> String {
    format!("Recorded by test_hybrid_scrub_trace_callers: {text} Expected: accept.")
}

const END: i64 = 1_000_000;

#[test]
fn second_caller() -> Result<()> {
    let mut host = Host::new(10_000, 250_000);
    host.on_keyframe.push((0, SecondCall::Scrub(500_000)));
    host.on_sample.push((30, SecondCall::Capture));
    host.run(END)?;
    host.call_as_second(SecondCall::Capture);
    host.scrub(END)?;
    host.on_sample.push((70, SecondCall::Capture));
    host.scrub(730_000)?;
    host.run(END)?;
    assert!(
        host.on_keyframe.is_empty() && host.on_sample.is_empty(),
        "every trigger fired"
    );
    assert_eq!(
        host.second_errors,
        [
            Error::AlreadyRunning,
            Error::AlreadyRunning,
            Error::AlreadyRunning
        ]
    );
    let lines = host.resolve();
    let text =
        "ramp to 1 s; p2 refused during the run and during a scrub; p2 captures, p1 scrubs to it.";
    emit_host(
        "scrub_second_caller",
        &note(text),
        &lines,
        "rec_scrub_second_caller",
        END,
        250_000,
    );
    Ok(())
}

#[test]
fn before_run() -> Result<()> {
    let mut host = Host::new(10_000, 250_000);
    let r = host.scrub(100_000);
    assert_eq!(
        r,
        Err(Error::Scrub(ScrubError::NoPrecedingKeyframe {
            target: us(100_000)
        }))
    );
    assert_eq!(host.capture(), Err(Error::NoRun));
    host.run(END)?;
    host.scrub(350_000)?;
    let lines = host.resolve();
    let text = "ramp; scrub and capture before any run, then run to 1 s and scrub to 350 ms.";
    emit_host(
        "scrub_before_run",
        &note(text),
        &lines,
        "rec_scrub_before_run",
        END,
        250_000,
    );
    Ok(())
}

#[test]
fn fixture_nominal() -> Result<()> {
    let mut host = Host::new(100, 100);
    host.run(300)?;
    host.scrub(150)?;
    host.run(300)?;
    let lines = host.resolve();
    emit_host(
        "fixture_nominal",
        "Run, scrub off the keyframe grid, continue. Expected: accept.",
        &lines,
        "nominal",
        300,
        100,
    );
    Ok(())
}

#[test]
fn fixture_two_callers() -> Result<()> {
    let mut host = Host::new(100, 100);
    host.on_keyframe.push((0, SecondCall::Scrub(100)));
    host.on_keyframe.push((100, SecondCall::Capture));
    host.run(300)?;
    host.call_as_second(SecondCall::Capture);
    host.scrub(300)?;
    assert_eq!(
        host.second_errors,
        [Error::AlreadyRunning, Error::AlreadyRunning]
    );
    assert_eq!(host.second_calls, 3);
    let lines = host.resolve();
    let text =
        "Scrub and capture refused during a run; capture and scrub after it. Expected: accept.";
    emit_host("fixture_two_callers", text, &lines, "two_callers", 300, 100);
    Ok(())
}
