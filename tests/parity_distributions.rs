// Copyright (c) 2026 the Sarita project authors

//! Parity with the Swift reference: `Distribution` samplers (fixture
//! `distributions.json`). Per case: `count` draws of one distribution from a fresh
//! generator, and the generator state after them. Doubles are compared bit for bit, integers exactly.
//!
//! The samplers live upstream in `sarita-core` (`Distribution`), which `sarita-sim` uses for every draw.
//!
//! | Field | Rule | Reason |
//! | :--- | :--- | :--- |
//! | `values` of `normal` | bit-exact; on a platform with a pinned table, also exactly the listed (case, index, recorded value) samples, each proven to be Box-Muller on the same draws with `cos` one ulp away | `cos` comes from the platform's math library. The fixture was recorded on macOS arm64 (the reference: no sample may differ there). On Linux x86_64 (glibc, correctly rounded `cos`) exactly the 30 samples of [`LINUX_X86_64`] differ in the last one or two bits (the seed-0 samples were checked with 200-bit arithmetic: glibc's `cos` and `ln` are the correctly rounded ones there). Any other platform prints its list and fails until it is pinned here. Same draws: `state_after` stays exact. |
//!
//! Everything else (exponential and Poisson samples, uniform integers, every `state_after`) is compared exactly.

mod parity;

use parity::{Diff, array_at, f64_at, field, generator_of, int_at, int_of, str_of};
use sarita_core::algorithms::Distribution;
use sarita_sim::Xoshiro256StarStar;
use serde_json::Value;

const FAMILY: &str = "distributions";

/// A normal sample allowed to differ from the reference by the platform's `cos`: (case index, value index, Swift's
/// recorded
/// bit pattern). The recorded value is pinned too, so a tampered fixture fails even at a listed position.
type Pinned = (usize, usize, &'static str);

/// Linux x86_64 (glibc): the normal samples a one-ulp `cos` explains, all 30 of them.
const LINUX_X86_64: &[Pinned] = &[
    (2, 4, "3fdf350771c980fc"),
    (2, 58, "bfdaa615db2187a5"),
    (2, 124, "3fef1b1909b9cbca"),
    (2, 154, "bfd125eaa6ff3175"),
    (2, 158, "bfe7064581907854"),
    (2, 194, "3feec98593e51602"),
    (2, 199, "bfee4986a8db4a2e"),
    (17, 1, "3fe9039f092211cc"),
    (17, 4, "bfe476622bab5ee4"),
    (17, 11, "bff084fb08d52122"),
    (17, 55, "bfe1bb9c1f1279f1"),
    (17, 67, "3fe7157d396dfbb9"),
    (17, 134, "bfebb39efab9d4ae"),
    (17, 142, "bffdc9dd80df46e7"),
    (17, 146, "3fc4f42c5a88c2c0"),
    (17, 169, "3ff58ecb7c42c42e"),
    (17, 171, "bfe713707062a717"),
    (17, 175, "bffcfc6fb5dc741d"),
    (17, 177, "3ffdecf74f08c022"),
    (18, 1, "40272073e124423a"),
    (18, 4, "40217133ba8a9424"),
    (18, 11, "401fbd827b956f6f"),
    (18, 169, "402963b2df10b10c"),
    (32, 91, "bff573ff7cf76132"),
    (32, 147, "3fe69e2a1fbd0612"),
    (32, 151, "bfcbbcae385c2aec"),
    (32, 158, "bff3a123e87fd078"),
    (32, 165, "3ff0f3b6f14f8bab"),
    (33, 91, "401d460041844f67"),
    (33, 165, "40283cedbc53e2eb"),
];

/// This platform's name and its pinned samples; `None`: not pinned yet (the main test prints the list and fails).
fn platform() -> (&'static str, Option<&'static [Pinned]>) {
    if cfg!(target_os = "macos") {
        ("macOS (the reference platform)", Some(&[]))
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        ("Linux x86_64", Some(LINUX_X86_64))
    } else {
        ("this platform", None)
    }
}

/// The mismatches of case `k`, and the normal samples that differ only by a one-ulp `cos`. With
/// `pinned`, such a sample is a mismatch unless it is listed with its recorded value, and a listed sample that is
/// not found (now exact, or tampered) is a mismatch too; with `None` they are only collected.
fn compare_case(
    k: usize,
    case: &Value,
    pinned: Option<&[Pinned]>,
) -> (Vec<String>, Vec<(usize, usize, String)>) {
    let mut d = Diff::default();
    let mut d5 = Vec::new();
    let mut g = generator_of(case);
    let count = usize::try_from(int_at(case, "count")).expect("count");
    let values = array_at(case, "values");
    d.eq("values.len() vs count", count, values.len());
    let kind = str_of(case, "distribution");
    for (i, v) in values.iter().enumerate() {
        let what = format!("{kind} value[{i}]");
        match kind {
            "exponential" => d.bits(
                what,
                v,
                Distribution::exponential(f64_at(case, "lambda"), &mut g),
            ),
            "normal" => {
                let (mean, std_dev) = (f64_at(case, "mean"), f64_at(case, "std_dev"));
                let before = g.clone();
                let x = Distribution::normal(mean, std_dev, &mut g);
                let recorded = parity::hex(parity::f64_of(v));
                if recorded != parity::hex(x) && swift_cos_explains(v, mean, std_dev, before) {
                    let listed = pinned.is_none_or(|p| p.contains(&(k, i, recorded.as_str())));
                    if !listed {
                        d.fail(format!(
                            "{what}: {recorded} differs by a one-ulp cos but is not pinned"
                        ));
                    }
                    d5.push((k, i, recorded));
                } else {
                    d.bits(what, v, x);
                }
            }
            "poisson" => {
                let k = Distribution::poisson(f64_at(case, "lambda"), &mut g);
                d.eq(
                    what,
                    int_of(v),
                    i64::try_from(k).expect("poisson sample fits i64"),
                );
            }
            "uniform_int" => {
                let x =
                    Distribution::uniform_int(int_at(case, "lower"), int_at(case, "upper"), &mut g);
                d.eq(what, int_of(v), x);
            }
            other => d.fail(format!("unknown distribution {other:?}")),
        }
    }
    for &(pk, pi, hex) in pinned.unwrap_or_default().iter().filter(|p| p.0 == k) {
        if !d5.iter().any(|(_, i, h)| *i == pi && h == hex) {
            d.fail(format!(
                "pinned sample ({pk}, {pi}, {hex}) is not a one-ulp cos difference here"
            ));
        }
    }
    d.state("state_after", field(case, "state_after"), &g);
    (d.done(), d5)
}

/// Whether Swift's sample is Box-Muller (`mean + std_dev * sqrt(-2 ln u1) * cos(2π u2)`, the formula of
/// `sarita-core`'s `Distribution::normal`) on the same two draws with `cos` one ulp away from this platform's:
/// the platform's `cos`, and nothing else.
fn swift_cos_explains(swift: &Value, mean: f64, std_dev: f64, mut g: Xoshiro256StarStar) -> bool {
    let u1 = g.next_f64().max(f64::from_bits(1));
    let u2 = g.next_f64();
    let c = (2.0 * std::f64::consts::PI * u2).cos();
    let r = (-2.0 * u1.ln()).sqrt();
    let target = parity::f64_of(swift).to_bits();
    [c.next_up(), c.next_down()]
        .iter()
        .any(|&c1| (mean + std_dev * (r * c1)).to_bits() == target)
}

#[test]
fn distributions_match_swift() {
    let fixture = parity::load(FAMILY);
    assert_eq!(fixture.cases.len(), 48);
    let (name, pinned) = platform();
    let mut failures = Vec::new();
    let mut d5 = Vec::new();
    for (k, case) in fixture.cases.iter().enumerate() {
        let (found, listed) = compare_case(k, case, pinned);
        failures.extend(found.into_iter().map(|m| format!("{FAMILY} case {k}: {m}")));
        d5.extend(listed);
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    eprintln!(
        "distributions on {name}: {} normal samples differ by a one-ulp cos (decision D5)",
        d5.len()
    );
    match pinned {
        Some(p) => assert_eq!(d5.len(), p.len(), "{name}: the pinned set is exact"),
        None => panic!(
            "{name} is not pinned: these {} normal samples differ only by a one-ulp cos; check them and add them as \
             a table for this platform in tests/parity_distributions.rs:\n{}",
            d5.len(),
            d5.iter()
                .map(|(k, i, h)| format!("    ({k}, {i}, \"{h}\"),"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    }
}

#[test]
fn the_reference_platform_allows_no_difference() {
    if cfg!(target_os = "macos") {
        assert_eq!(platform().1, Some(&[][..]));
    }
    assert_eq!(LINUX_X86_64.len(), 30);
}

/// The forced-zero cases: state (1, 0, 0, 0), whose first draw is 0, gives `-0.0` for the exponential (Swift
/// clamps the draw to the least non-zero magnitude, and `-ln(1 - 5e-324) = -0`).
#[test]
fn forced_zero_cases_are_present() {
    let fixture = parity::load(FAMILY);
    let zero: Vec<&Value> = fixture
        .cases
        .iter()
        .filter(|c| c.get("note").is_some())
        .collect();
    assert_eq!(zero.len(), 3);
    let exp = zero
        .iter()
        .find(|c| c["distribution"] == "exponential")
        .expect("exponential");
    assert_eq!(exp["values"][0], "8000000000000000");
}

/// Compares one in-memory case with this platform's table (an empty one off the pinned platforms).
fn compare(k: usize, case: &Value) -> Vec<String> {
    compare_case(k, case, Some(platform().1.unwrap_or_default())).0
}

const ON_LINUX_X86_64: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// A sample moved by `ulps` in case `k` of an in-memory copy of the fixture.
fn tampered(k: usize, i: usize, ulps: i64) -> Value {
    let mut case = parity::load(FAMILY).cases[k].clone();
    let x = parity::f64_of(&case["values"][i]).to_bits();
    let moved = x.checked_add_signed(ulps).expect("in range");
    case["values"][i] = Value::String(parity::hex(f64::from_bits(moved)));
    case
}

#[test]
fn distributions_comparison_can_fail() {
    let fixture = parity::load(FAMILY);
    assert!(compare(0, &fixture.cases[0]).is_empty());
    let mut case = fixture.cases[0].clone();
    case["values"][3] = Value::String("3ff0000000000000".to_owned());
    let found = compare(0, &case);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("exponential value[3]"));

    // A normal sample a few ulps off, not explained by a one-ulp `cos`, is not tolerated.
    let found = compare(2, &tampered(2, 0, 5));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("normal value[0]"));
}

/// A small tamper the comparison must notice: one ulp added to a recorded normal sample. Case 2 value 0 is not pinned, and its +1 ulp
/// is explained by a one-ulp `cos` (the old 5 % allowance accepted it); case 2 value 4 is pinned at its recorded value.
#[test]
fn one_ulp_on_a_normal_sample_fails_pinned_or_not() {
    let case = tampered(2, 0, 1);
    let found = compare(2, &case);
    assert_eq!(found.len(), 1, "{found:?}");
    if ON_LINUX_X86_64 {
        let (_, d5) = compare_case(2, &case, None);
        assert!(
            d5.iter().any(|(_, i, _)| *i == 0),
            "the tamper is cos-explainable"
        );
        assert!(found[0].contains("not pinned"), "{found:?}");
    }

    assert!(LINUX_X86_64.iter().any(|p| (p.0, p.1) == (2, 4)));
    for ulps in [1, -1] {
        let found = compare(2, &tampered(2, 4, ulps));
        assert!(
            !found.is_empty(),
            "a pinned sample moved by {ulps} ulp is accepted"
        );
        if ON_LINUX_X86_64 {
            assert!(
                found.iter().any(|m| m.contains("pinned sample (2, 4,")),
                "{found:?}"
            );
        }
    }
}
