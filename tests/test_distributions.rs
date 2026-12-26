// Copyright (c) 2026 the Sarita project authors

//! Swift `StochasticDistributionTests` with Swift's seeds, sample counts and bounds. The samplers are upstream in
//! `sarita-core` (`Distribution`, `Xoshiro256StarStar`), which this crate uses for every draw; their bit-exact
//! parity with Swift is `tests/parity_distributions.rs` and `tests/parity_generator.rs`.
//!
//! | Swift test (StochasticDistributionTests) | Rust test |
//! | :--- | :--- |
//! | `prngDeterminism` | `prng_determinism` |
//! | `uniformDoubleBounds` | `uniform_double_bounds` |
//! | `exponentialMeanConvergence` | `exponential_mean_convergence` |
//! | `normalDistributionConvergence` | `normal_distribution_convergence` |
//! | `poissonMeanConvergence` | `poisson_mean_convergence` |

use sarita_core::algorithms::Distribution;
use sarita_sim::Xoshiro256StarStar;

#[test]
fn prng_determinism() {
    let mut rng1 = Xoshiro256StarStar::new(0xCAFE_BABE);
    let mut rng2 = Xoshiro256StarStar::new(0xCAFE_BABE);
    for _ in 0..100 {
        assert_eq!(rng1.next_u64(), rng2.next_u64());
    }
}

#[test]
fn uniform_double_bounds() {
    let mut rng = Xoshiro256StarStar::new(42);
    for _ in 0..1_000 {
        let d = rng.next_f64();
        assert!((0.0..1.0).contains(&d), "{d}");
    }
}

#[test]
fn exponential_mean_convergence() {
    let mut rng = Xoshiro256StarStar::new(12345);
    let lambda = 2.0; // mean 1/λ = 0.5
    let n = 10_000;
    let mut sum = 0.0;
    for _ in 0..n {
        let sample = Distribution::exponential(lambda, &mut rng);
        assert!(sample >= 0.0);
        sum += sample;
    }
    assert!((sum / f64::from(n) - 1.0 / lambda).abs() < 0.03);
}

#[test]
fn normal_distribution_convergence() {
    let mut rng = Xoshiro256StarStar::new(99999);
    let (mean, std_dev) = (10.0, 2.0);
    let n = 10_000;
    let sum: f64 = (0..n)
        .map(|_| Distribution::normal(mean, std_dev, &mut rng))
        .sum();
    assert!((sum / f64::from(n) - mean).abs() < 0.1);
}

#[test]
fn poisson_mean_convergence() {
    let mut rng = Xoshiro256StarStar::new(54321);
    let lambda = 5.0;
    let n = 10_000;
    let mut sum = 0u64;
    for _ in 0..n {
        sum += Distribution::poisson(lambda, &mut rng);
    }
    assert!((sum as f64 / f64::from(n) - lambda).abs() < 0.1);
}
