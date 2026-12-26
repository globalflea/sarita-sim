# Sarita Sim

Deterministic discrete-event simulation in Rust, as a library: the same seed and the same inputs give the same run,
event for event. Nothing in the kernel reads the wall clock.

- Time, clock and events: whole nanoseconds, a future event list with a stable order for ties, cancellation and
  snapshots, a virtual network with delays, jitter and losses, queues and resources with their statistics.
- Choices: every random decision goes through an oracle, so a run can be recorded, replayed, or forced to take another
  branch.
- `verification`: properties in linear temporal logic with a margin, checked on a finished trace or while a run goes on.
- `explorer`: runs a model under many schedules, reports a counterexample when a property fails, and shortens it.
- `checkpoint`: keyframes, and going back to an earlier time of a run.
- `dynamics/`: a second package, `sarita-sim-dynamics`, for models in continuous time (differential equations, sampled
  controllers, block diagrams). Much of it is ported from [PySim](https://github.com/aldebjer/pysim), and its integrators
  follow [Boost.Numeric.Odeint](https://github.com/boostorg/odeint), with the dense output of E. Hairer's and G. Wanner's
  [DOPRI5](http://www.unige.ch/~hairer/software.html); see [NOTICE](NOTICE).

## Status

Version 0.x: the interface may change between versions.

## Use

The crate is not on crates.io. Depend on it by git tag (replace `<tag>` with one from the repository's tag list):

```toml
[dependencies]
sarita-sim = { git = "https://github.com/globalflea/sarita-sim", tag = "<tag>" }
```

It depends on [sarita-core](https://github.com/globalflea/sarita-core), which cargo fetches the same way. Features, all
off by default:

- `hybrid`: events together with models in continuous time (it uses `dynamics/`).
- `scenario`: scenarios and monitors as JSON documents. It includes `hybrid`.
- `ffi`: C signatures for running a scenario. It includes `scenario`. The functions are not exported as symbols: a crate
  of your own does that.
- `journal`: a journal of checkpoints on disk, and recovery from it.
- `pacer`: runs a simulation in step with a clock you pass in.
- `wal`: the asynchronous log of sarita-core (needs Tokio).
- `cli`: the program `sarita-sim-cli`, four benchmarks.

```sh
cargo run --release --features cli --bin sarita-sim-cli -- --help
```

## Build and test

Needs Rust 1.88 or newer; the tests of `dynamics/` with the feature `serde` need 1.91.

```sh
cargo build
cargo test
cargo test --all-features
cargo test --manifest-path dynamics/Cargo.toml --features serde
```

## How this was built

Much of this code was written with AI coding assistants, Anthropic's Claude and Google's Gemini, under the author's direction and review. The author is responsible for it.

## Licence

Apache License, Version 2.0; parts are derived from projects under the BSD and Boost licences. See [LICENSE](LICENSE),
[NOTICE](NOTICE) and [LICENSES](LICENSES).
