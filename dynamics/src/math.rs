// Copyright (c) 2026 the Sarita project authors

//! The one module numeric code takes transcendental functions from, so the math library can be swapped later
//! (bit parity with Swift holds only while both use the same platform `libm`). Also the Swift semantics `std` lacks:
//! Swift's `max`/`min` (`y >= x ? y : x`, `y < x ? y : x`: the first argument wins on NaN and ties) and `Double.ulp`.

/// `sin(x)` from the platform math library.
#[inline]
pub fn sin(x: f64) -> f64 {
    x.sin()
}

/// `cos(x)` from the platform math library.
#[inline]
pub fn cos(x: f64) -> f64 {
    x.cos()
}

/// `exp(x)` from the platform math library.
#[inline]
pub fn exp(x: f64) -> f64 {
    x.exp()
}

/// `log(x)` (natural logarithm) from the platform math library.
#[inline]
pub fn ln(x: f64) -> f64 {
    x.ln()
}

/// `pow(x, y)` from the platform math library (Swift `Foundation.pow`).
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}

/// `sqrt(x)` (correctly rounded by IEEE 754; here so all numeric functions come from one place).
#[inline]
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

/// Swift `max(x, y)`: `y >= x ? y : x`. Unlike `f64::max` it returns `x` when either is NaN, and `y` on `0.0, -0.0`.
#[inline]
pub fn swift_max(x: f64, y: f64) -> f64 {
    if y >= x { y } else { x }
}

/// Swift `min(x, y)`: `y < x ? y : x`. Unlike `f64::min` it returns `x` when either is NaN.
#[inline]
pub fn swift_min(x: f64, y: f64) -> f64 {
    if y < x { y } else { x }
}

/// Swift `Double.ulp`: the distance from `|x|` to the next larger representable magnitude (`f64::MAX` gives 2^971,
/// zero gives the smallest subnormal); NaN for NaN and infinities.
pub fn ulp(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let a = x.abs();
    if a == f64::MAX {
        a - a.next_down()
    } else {
        a.next_up() - a
    }
}
