// Copyright (c) 2026 the Sarita project authors

//! `bench-mesh`: the cost of `VirtualMesh::route` with drops and jitter. A busy
//! mesh: `nodes` nodes, every node sends to every other node each millisecond of virtual time for `seconds`
//! virtual seconds; every link drops with probability 0.1, 5 ms latency, 2 ms jitter. Routed four times from seed
//! 42: the plain generator, the generator as a generic oracle (one code path in Rust, kept for Swift's two lines),
//! a `RecordingOracle`, and a `ReplayOracle` of that recording.

use crate::CliError;
use crate::args::Args;
use crate::output::{Report, per, say, time};
use sarita_sim::{
    ChoiceOracle, LinkProperties, RecordingOracle, ReplayOracle, RngSnapshot, VirtualMesh,
    VirtualTime, Xoshiro256StarStar,
};

pub const OPTIONS: &[&str] = &["nodes", "seconds", "seed"];

const DROP_RATE: f64 = 0.1;

/// Routes every packet of the busy mesh through `oracle`; returns the packets delivered.
fn drive(
    mesh: &VirtualMesh,
    nodes: &[String],
    seconds: u64,
    oracle: &mut dyn ChoiceOracle,
) -> Result<u64, CliError> {
    let mut delivered = 0;
    for ms in 0..seconds.saturating_mul(1_000) {
        let sent_at = VirtualTime::from_millis(ms).map_err(CliError::failed)?;
        for source in nodes {
            for destination in nodes.iter().filter(|d| *d != source) {
                let routing = mesh
                    .route(source, destination, sent_at, oracle)
                    .map_err(CliError::failed)?;
                if routing.arrival().is_some() {
                    delivered += 1;
                }
            }
        }
    }
    Ok(delivered)
}

pub fn run(args: &Args) -> Result<(), CliError> {
    let count = args.positive("nodes", 10)?;
    let seconds = args.positive("seconds", 10)?;
    let seed = args.get("seed", 42_u64)?;
    let nodes: Vec<String> = (0..count).map(|k| format!("n{k}")).collect();
    let packets = count * (count - 1) * seconds * 1_000;
    let ms = |n| VirtualTime::from_millis(n).map_err(CliError::failed);
    let mesh = VirtualMesh::new(LinkProperties::new(ms(5)?, ms(2)?, DROP_RATE));
    let json = args.json;
    say(
        json,
        format!(
            "Mesh benchmark: {count} nodes, all-to-all every 1 ms, {seconds} s virtual ({packets} packets), drop {DROP_RATE}, jitter 2 ms"
        ),
    );

    let mut plain = Xoshiro256StarStar::new(seed);
    let (delivered, plain_time) = time(|| drive(&mesh, &nodes, seconds, &mut plain));
    let delivered = delivered?;
    say(
        json,
        format!(
            "  Xoshiro256StarStar:      {plain_time:?}  ({delivered} delivered, ≈ {:?} per packet)",
            per(plain_time, packets)
        ),
    );

    let mut generic = Xoshiro256StarStar::new(seed);
    let oracle: &mut dyn ChoiceOracle = &mut generic;
    let (generic_delivered, generic_time) = time(|| drive(&mesh, &nodes, seconds, oracle));
    let generic_delivered = generic_delivered?;
    say(
        json,
        format!(
            "  oracle: Xoshiro (generic): {generic_time:?}  ({generic_delivered} delivered, ≈ {:?} per packet)",
            per(generic_time, packets)
        ),
    );

    let mut recording = RecordingOracle::seeded(seed);
    let (recorded, record_time) = time(|| drive(&mesh, &nodes, seconds, &mut recording));
    let recorded = recorded?;
    let entries = recording.log().entries.len() as u64;
    let bytes = recording
        .log()
        .encoded_swift_compatible()
        .map_err(CliError::failed)?
        .len() as u64;
    say(
        json,
        format!(
            "  oracle: RecordingOracle: {record_time:?}  ({recorded} delivered, ≈ {:?} per packet)",
            per(record_time, packets)
        ),
    );
    say(
        json,
        format!(
            "    log: {entries} entries = {} per simulated second, {bytes} bytes JSON ({} per entry)",
            entries / seconds,
            bytes / entries.max(1)
        ),
    );

    let mut replay = ReplayOracle::new(recording.into_log()).map_err(CliError::failed)?;
    let (replayed, replay_time) = time(|| drive(&mesh, &nodes, seconds, &mut replay));
    let replayed = replayed?;
    let complete = replay.is_complete();
    let matches = RngSnapshot::of(replay.generator()) == RngSnapshot::of(&plain);
    say(
        json,
        format!(
            "  oracle: ReplayOracle:    {replay_time:?}  ({replayed} delivered, complete: {complete}, generator matches: {matches})"
        ),
    );

    if json {
        let mut report = Report::default();
        report.workload("nodes", count);
        report.workload("seconds", seconds);
        report.workload("seed", seed);
        report.workload("drop_rate", DROP_RATE);
        report.workload("latency_ms", 5);
        report.workload("jitter_ms", 2);
        report.count("packets", packets);
        report.count("delivered_plain", delivered);
        report.count("delivered_generic", generic_delivered);
        report.count("delivered_recording", recorded);
        report.count("delivered_replay", replayed);
        report.count("log_entries", entries);
        report.count("log_bytes", bytes);
        report.count("replay_complete", complete);
        report.count("generator_matches", matches);
        report.wall("plain", plain_time);
        report.wall("generic", generic_time);
        report.wall("recording", record_time);
        report.wall("replay", replay_time);
        report.print_json("bench-mesh");
    }
    Ok(())
}
