// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The variable table of `PysimVars.__repr__`
//! and the two C `printf` conversions it uses, `%.1f` and `%.3g`, written out because Rust has no `printf`.

use std::fmt;

use super::{Shape, VariableSet};

/// Swift `formatNumber`: `%.1f` for whole numbers below 1000 in magnitude, `%.3g` otherwise.
pub fn format_number(value: f64) -> String {
    if value == value.round() && value.abs() < 1000.0 {
        // `rounded()` is half away from zero, as `f64::round`; both compare equal only for whole values.
        format!("{value:.1}")
    } else {
        format_g3(value)
    }
}

/// C `%.3g`: three significant digits, `%f` style for decimal exponents -4..=2, `%e` style otherwise, trailing
/// zeros (and a trailing point) removed; `nan` (any sign: Darwin's `printf`, the reference platform), `inf`, `-inf`.
pub fn format_g3(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // The exponent after rounding to 3 significant digits decides the style (C11 §7.21.6.1).
    let e_form = format!("{value:.2e}"); // e.g. "-1.23e5": correctly rounded, like printf
    let (mantissa, exp) = e_form.split_once('e').unwrap_or((e_form.as_str(), "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    if (-4..3).contains(&x) {
        let decimals = usize::try_from(2 - x).unwrap_or(0);
        strip_zeros(&format!("{value:.decimals$}"))
    } else {
        let sign = if x < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", strip_zeros(mantissa), x.unsigned_abs())
    }
}

fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

/// Swift `formatRow`: name right-aligned in 10 columns, value right-aligned in 8, two spaces between. Widths count
/// characters (Swift counts grapheme clusters; equal for the ASCII names models use).
fn row(name: &str, value: &str, desc: &str) -> String {
    format!("{name:>10}  {value:>8}  {desc}")
}

impl fmt::Display for VariableSet {
    /// The table of every variable sorted by name: scalars and each vector element on its own row (`---` for an
    /// empty vector), matrices as `rows x cols`; descriptions cut at the first newline.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = vec![
            "      name     value  description".to_string(),
            "----------  --------  -------------".to_string(),
        ];
        let mut refs: Vec<_> = self.all_names().filter_map(|n| self.slot(n)).collect();
        refs.sort_by(|a, b| self.name(*a).cmp(self.name(*b)));
        for r in refs {
            let (name, values) = (self.name(r), self.values(r));
            let short = self.description(r).unwrap_or("").split('\n').next().unwrap_or("");
            match self.shape(r) {
                Some(Shape::Scalar) => {
                    let v = values.first().copied().unwrap_or(f64::NAN);
                    lines.push(row(name, &format_number(v), short));
                }
                Some(Shape::Vector(_)) => match values.split_first() {
                    Some((first, rest)) => {
                        lines.push(row(name, &format_number(*first), short));
                        lines.extend(rest.iter().map(|v| row("", &format_number(*v), "")));
                    }
                    None => lines.push(row(name, "---", short)),
                },
                Some(Shape::Matrix(nr, nc)) => lines.push(row(name, &format!("{nr}x{nc}"), short)),
                None => {}
            }
        }
        f.write_str(&lines.join("\n"))
    }
}
