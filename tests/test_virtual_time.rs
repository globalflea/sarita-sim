// Copyright (c) 2026 the Sarita project authors

use sarita_sim::{SimError, VirtualTime};

#[test]
fn test_virtual_time_creation_and_ticks() {
    let t = VirtualTime::from_ticks(42);
    assert_eq!(t.ticks(), 42);
    assert_eq!(t.to_string(), "42ns");
}

#[test]
fn test_virtual_time_checked_add_and_sub() {
    let t1 = VirtualTime::from_millis(5).unwrap();
    let t2 = VirtualTime::from_millis(10).unwrap();
    let sum = t1.checked_add(t2).unwrap();
    assert_eq!(sum.ticks(), 15_000_000);

    let diff = t2.checked_sub(t1).unwrap();
    assert_eq!(diff.ticks(), 5_000_000);

    // Overflow check
    let max = VirtualTime::MAX;
    assert_eq!(
        max.checked_add(VirtualTime::from_ticks(1)),
        Err(SimError::TimeOverflow)
    );

    // Underflow check
    assert_eq!(t1.checked_sub(t2), Err(SimError::TimeOverflow));
}

#[test]
fn test_virtual_time_ordering() {
    let t1 = VirtualTime::from_ticks(100);
    let t2 = VirtualTime::from_ticks(200);
    assert!(t1 < t2);
    assert_eq!(t1.min(t2), t1);
    assert_eq!(t1.max(t2), t2);
}

#[test]
fn from_secs_f64_rounds_to_the_nearest_whole_microsecond() {
    let t = |s: f64| VirtualTime::from_secs_f64(s).expect("valid");
    assert_eq!(t(1.5).ticks(), 1_500_000_000);
    assert_eq!(t(0.000_001_4).ticks(), 1_000);
    assert_eq!(t(0.000_001_6).ticks(), 2_000);
    assert_eq!(t(0.000_000_5).ticks(), 1_000, "halves round away from zero");
    assert_eq!(t(0.000_000_499).ticks(), 0);
    assert_eq!(t(-0.0), VirtualTime::ZERO);
    assert!(t(123.456_789_1).is_whole_micros());
}

#[test]
fn from_secs_f64_rejects_invalid_and_out_of_range_values() {
    for bad in [-1.0, -1e-12, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            matches!(
                VirtualTime::from_secs_f64(bad),
                Err(SimError::InvalidTime(_))
            ),
            "{bad}"
        );
    }
    // u64::MAX ns is about 1.8e10 s.
    assert_eq!(
        VirtualTime::from_secs_f64(2e10),
        Err(SimError::TimeOverflow)
    );
    assert_eq!(
        VirtualTime::from_secs_f64(1e300),
        Err(SimError::TimeOverflow)
    );
    assert!(VirtualTime::from_secs_f64(1.8e10).is_ok());
}

#[test]
fn as_millis_and_is_whole_micros() {
    assert_eq!(VirtualTime::from_ticks(2_999_999).as_millis(), 2);
    assert_eq!(VirtualTime::from_ticks(3_000_000).as_millis(), 3);
    assert!(VirtualTime::from_ticks(5_000).is_whole_micros());
    assert!(VirtualTime::ZERO.is_whole_micros());
    assert!(!VirtualTime::from_ticks(5_001).is_whole_micros());
}

#[test]
fn scaled_rounds_the_scaled_microsecond_count() {
    let us = |n: u64| VirtualTime::from_micros(n).expect("in range");
    assert_eq!(us(10).scaled(1.5), Ok(us(15)));
    assert_eq!(us(3).scaled(0.5), Ok(us(2)), "1.5 µs rounds away from zero");
    assert_eq!(us(3).scaled(0.0), Ok(VirtualTime::ZERO));
    assert_eq!(VirtualTime::from_ticks(1_400).scaled(1.0), Ok(us(1)));
    assert_eq!(VirtualTime::from_ticks(1_600).scaled(1.0), Ok(us(2)));
    for bad in [-0.5, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(us(1).scaled(bad), Err(SimError::InvalidTime(_))),
            "{bad}"
        );
    }
    assert_eq!(VirtualTime::MAX.scaled(2.0), Err(SimError::TimeOverflow));
}

#[test]
fn checked_mul_reports_overflow() {
    assert_eq!(
        VirtualTime::from_ticks(7).checked_mul(6),
        Ok(VirtualTime::from_ticks(42))
    );
    assert_eq!(VirtualTime::MAX.checked_mul(2), Err(SimError::TimeOverflow));
}

#[test]
fn operators_saturate_and_checked_forms_report() {
    let one = VirtualTime::from_ticks(1);
    assert_eq!(VirtualTime::MAX + one, VirtualTime::MAX);
    assert_eq!(VirtualTime::ZERO - one, VirtualTime::ZERO);
    assert_eq!(
        VirtualTime::ZERO.checked_sub(one),
        Err(SimError::TimeOverflow)
    );
}
