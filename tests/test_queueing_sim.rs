// Copyright (c) 2026 the Sarita project authors

//! Queueing simulations on the kernel (`FutureEventList` + `step_next` + seeded `Distribution::exponential`)
//! against closed-form M/M/1 and M/M/c results, and the determinism, snapshot and rewind gates.
//!
//! Durations are exponential draws converted with `VirtualTime::from_secs_f64` (rounded to whole µs). Each
//! run uses a fixed seed and a fixed horizon (given per test), so the results are the same on every run; the
//! tolerance against the closed form (5 % relative) is several standard errors at these run lengths.

use sarita_core::algorithms::Distribution;
use sarita_sim::{
    ClockSnapshot, FutureEventList, FutureEventListSnapshot, QueuingMetrics, RequesterId,
    ResourceSnapshot, RngSnapshot, SimulationClock, SimulationResource, VirtualTime,
    Xoshiro256StarStar, step_next,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Arrival,
    Done(RequesterId),
}

#[derive(Debug, Clone)]
struct Sim {
    clock: SimulationClock,
    fel: FutureEventList<Job>,
    resource: SimulationResource,
    rng: Xoshiro256StarStar,
    next_id: u64,
    lambda: f64,
    mu: f64,
}

#[derive(Debug, Clone)]
struct SimSnapshot {
    clock: ClockSnapshot,
    fel: FutureEventListSnapshot<Job>,
    resource: ResourceSnapshot,
    rng: RngSnapshot,
    next_id: u64,
}

impl Sim {
    fn new(seed: u64, servers: usize, lambda: f64, mu: f64) -> Self {
        let mut sim = Self {
            clock: SimulationClock::new(),
            fel: FutureEventList::new(),
            resource: SimulationResource::new("server", servers).unwrap(),
            rng: Xoshiro256StarStar::new(seed),
            next_id: 0,
            lambda,
            mu,
        };
        let first = sim.draw(lambda);
        sim.fel.schedule(first, 0, Job::Arrival);
        sim
    }

    fn draw(&mut self, rate: f64) -> VirtualTime {
        VirtualTime::from_secs_f64(Distribution::exponential(rate, &mut self.rng)).unwrap()
    }

    fn after(&mut self, rate: f64) -> VirtualTime {
        let delay = self.draw(rate);
        self.clock.now().checked_add(delay).unwrap()
    }

    /// Processes the next event if it is due by `horizon`; `false` when there is none.
    fn step(&mut self, horizon: VirtualTime) -> bool {
        if self.fel.next_due().is_none_or(|due| due > horizon) {
            return false;
        }
        let event = step_next(&mut self.clock, &mut self.fel).unwrap().unwrap();
        let now = event.time;
        match event.payload {
            Job::Arrival => {
                let id = RequesterId(self.next_id);
                self.next_id += 1;
                if self.resource.request(id, now).unwrap() {
                    let done = self.after(self.mu);
                    self.fel.schedule(done, 0, Job::Done(id));
                }
                let next = self.after(self.lambda);
                self.fel.schedule(next, 0, Job::Arrival);
            }
            Job::Done(id) => {
                if let Some(next) = self.resource.release(id, now).unwrap() {
                    let done = self.after(self.mu);
                    self.fel.schedule(done, 0, Job::Done(next));
                }
            }
        }
        true
    }

    fn run(&mut self, horizon: VirtualTime) -> QueuingMetrics {
        while self.step(horizon) {}
        self.resource.metrics(horizon).unwrap()
    }

    fn snapshot(&self) -> SimSnapshot {
        SimSnapshot {
            clock: self.clock.snapshot(),
            fel: self.fel.snapshot(),
            resource: self.resource.snapshot(),
            rng: RngSnapshot::of(&self.rng),
            next_id: self.next_id,
        }
    }

    fn restore(&mut self, snap: &SimSnapshot) {
        self.clock.restore(&snap.clock);
        self.fel.restore(&snap.fel).unwrap();
        self.resource.restore(&snap.resource).unwrap();
        self.rng = snap.rng.generator().unwrap();
        self.next_id = snap.next_id;
    }
}

fn secs(s: u64) -> VirtualTime {
    VirtualTime::from_secs(s).unwrap()
}

fn close(actual: f64, expected: f64, tolerance: f64, what: &str) {
    let error = (actual - expected).abs() / expected;
    eprintln!("{what}: {actual} (closed form {expected}, relative error {error:.4})");
    assert!(
        error <= tolerance,
        "{what}: {actual} vs closed form {expected} (relative error {error})"
    );
}

/// Exact equality including the bit patterns of the integrals (the JSON form stores them exactly).
fn same(a: &QueuingMetrics, b: &QueuingMetrics) -> bool {
    serde_json::to_string(a).unwrap() == serde_json::to_string(b).unwrap()
}

/// M/M/1 with λ = 0.5/s, μ = 1/s (ρ = 0.5): L = ρ/(1−ρ) = 1, Lq = ρ²/(1−ρ) = 0.5, W = 1/(μ−λ) = 2 s,
/// Wq = ρ/(μ−λ) = 1 s. Seed 2026, horizon 400 000 s (about 200 000 customers).
#[test]
fn mm1_matches_closed_form() {
    let m = Sim::new(2026, 1, 0.5, 1.0).run(secs(400_000));
    let tol = 0.05;
    close(m.average_system_length(), 1.0, tol, "L");
    close(m.average_queue_length(), 0.5, tol, "Lq");
    close(m.average_server_occupancy(), 0.5, tol, "utilisation");
    close(m.average_sojourn_time().as_secs_f64(), 2.0, tol, "W");
    close(m.average_wait_time().as_secs_f64(), 1.0, tol, "Wq");
    close(m.arrival_rate(), 0.5, tol, "λ");
    assert!(m.validate_system_littles_law(0.01));
    assert!(m.validate_queue_littles_law(0.01));
}

/// M/M/c with c = 3, λ = 2/s, μ = 1/s (a = 2, ρ = 2/3): Erlang C gives P0 = 1/9, Lq = 8/9, Wq = 4/9 s,
/// L = Lq + a = 26/9, W = 13/9 s. Seed 7, horizon 100 000 s (about 200 000 customers).
#[test]
fn mmc_matches_erlang_c() {
    let (c, lambda, mu) = (3usize, 2.0f64, 1.0f64);
    let a = lambda / mu;
    let rho = a / c as f64;
    let factorial = |n: usize| (1..=n).map(|k| k as f64).product::<f64>();
    let sum: f64 = (0..c).map(|k| a.powi(k as i32) / factorial(k)).sum();
    let tail = a.powi(c as i32) / (factorial(c) * (1.0 - rho));
    let p0 = 1.0 / (sum + tail);
    let lq = p0 * a.powi(c as i32) * rho / (factorial(c) * (1.0 - rho).powi(2));
    assert!((lq - 8.0 / 9.0).abs() < 1e-12);

    let m = Sim::new(7, c, lambda, mu).run(secs(100_000));
    let tol = 0.05;
    close(m.average_queue_length(), lq, tol, "Lq");
    close(m.average_system_length(), lq + a, tol, "L");
    close(m.average_server_occupancy(), a, tol, "busy servers");
    close(m.average_wait_time().as_secs_f64(), lq / lambda, tol, "Wq");
    close(
        m.average_sojourn_time().as_secs_f64(),
        lq / lambda + 1.0 / mu,
        tol,
        "W",
    );
    assert!(m.validate_system_littles_law(0.01));
}

#[test]
fn a_seeded_run_is_deterministic() {
    let a = Sim::new(99, 2, 1.5, 1.0).run(secs(5_000));
    let b = Sim::new(99, 2, 1.5, 1.0).run(secs(5_000));
    assert!(same(&a, &b));
    let c = Sim::new(100, 2, 1.5, 1.0).run(secs(5_000));
    assert!(!same(&a, &c));
}

/// Snapshot after 1000 events, then (a) continue, (b) restore into a fresh simulation and continue, (c) after the
/// end, rewind the first simulation to the snapshot and replay: all three end bit-identical.
#[test]
fn snapshot_restore_and_rewind_replay_are_bit_identical() {
    let horizon = secs(20_000);
    let mut original = Sim::new(5, 1, 0.9, 1.0);
    for _ in 0..1_000 {
        assert!(original.step(horizon));
    }
    let mid = original.snapshot();
    let uninterrupted = original.run(horizon);
    let final_state = original.resource.snapshot();

    let mut fresh = Sim::new(12345, 1, 0.9, 1.0);
    fresh.restore(&mid);
    let restored = fresh.run(horizon);
    assert!(same(&uninterrupted, &restored));
    assert_eq!(fresh.resource.snapshot(), final_state);

    original.restore(&mid);
    assert_eq!(original.resource.snapshot(), mid.resource);
    let replayed = original.run(horizon);
    assert!(same(&uninterrupted, &replayed));
    assert_eq!(original.resource.snapshot(), final_state);
}
