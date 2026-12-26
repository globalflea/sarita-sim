// Copyright (c) 2026 the Sarita project authors

//! Synthetic `OdeProblem`s for the integrator tests: linear systems with closed forms, a recorder of every
//! derivative call, observation and step attempt, and switches for the observer verdict, `x` rewrites and failures.
//! The same catalogue names the problems of the Swift-recorded fixtures (`tests/fixtures/README.md`).

#![allow(dead_code)] // each test binary uses a different part

use sarita_sim_dynamics::ode::Attempt;
use sarita_sim_dynamics::{DynError, Observation, OdeProblem, Verdict, math};

/// Right-hand sides with known solutions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rhs {
    /// `x' = -x`, `x(t) = x0 e^{-t}`.
    Decay,
    /// `x' = v`, `v' = -4 x` (`ω = 2`), `x(t) = x0 cos 2t + v0/2 sin 2t`.
    Harmonic,
    /// `x1' = -x1 + x2`, `x2' = -40 x2`: two time scales 40 apart.
    Stiff,
    /// `x' = 0`: every error estimate is exactly 0.
    Constant,
    /// `x' = 1`.
    Ramp,
    /// `x' = 1` where `x` is a whole number, NaN elsewhere: `k1` is finite but the later stages are not, so the
    /// error ratio is NaN (an all-NaN derivative would give ratio 0: Swift's `scale > 0` test fails on NaN).
    NotANumber,
    /// Swift's library `VanDerPol` with its default inputs `a = b = 1`: `x' = a x (b - y²) - y`, `y' = x`. No
    /// closed form.
    VanDerPol,
}

impl Rhs {
    /// The fixture name of this right-hand side.
    pub fn name(self) -> &'static str {
        match self {
            Self::Decay => "decay",
            Self::Harmonic => "harmonic",
            Self::Stiff => "stiff",
            Self::Constant => "constant",
            Self::Ramp => "ramp",
            Self::NotANumber => "nan",
            Self::VanDerPol => "vanderpol",
        }
    }

    /// Looks up a fixture name.
    pub fn from_name(s: &str) -> Option<Self> {
        [
            Self::Decay,
            Self::Harmonic,
            Self::Stiff,
            Self::Constant,
            Self::Ramp,
            Self::NotANumber,
            Self::VanDerPol,
        ]
        .into_iter()
        .find(|r| r.name() == s)
    }

    fn eval(self, x: &[f64], dxdt: &mut [f64]) {
        match self {
            Self::Decay => dxdt[0] = -x[0],
            Self::Harmonic => {
                dxdt[0] = x[1];
                dxdt[1] = -4.0 * x[0];
            }
            Self::Stiff => {
                dxdt[0] = -x[0] + x[1];
                dxdt[1] = -40.0 * x[1];
            }
            Self::Constant => dxdt.iter_mut().for_each(|d| *d = 0.0),
            Self::Ramp => dxdt.iter_mut().for_each(|d| *d = 1.0),
            Self::NotANumber => {
                for (d, &v) in dxdt.iter_mut().zip(x) {
                    *d = if v == v.floor() { 1.0 } else { f64::NAN };
                }
            }
            Self::VanDerPol => {
                let (a, b) = (1.0, 1.0);
                dxdt[0] = a * x[0] * (b - x[1] * x[1]) - x[1];
                dxdt[1] = x[0];
            }
        }
    }

    /// Exact solution at `t` from `x0` at time 0.
    pub fn exact(self, x0: &[f64], t: f64) -> Vec<f64> {
        match self {
            Self::Decay => vec![x0[0] * math::exp(-t)],
            Self::Harmonic => vec![
                x0[0] * math::cos(2.0 * t) + x0[1] / 2.0 * math::sin(2.0 * t),
                -2.0 * x0[0] * math::sin(2.0 * t) + x0[1] * math::cos(2.0 * t),
            ],
            Self::Stiff => {
                let c = x0[1] / 39.0;
                vec![
                    (x0[0] + c) * math::exp(-t) - c * math::exp(-40.0 * t),
                    x0[1] * math::exp(-40.0 * t),
                ]
            }
            Self::Constant => x0.to_vec(),
            Self::Ramp => x0.iter().map(|v| v + t).collect(),
            Self::NotANumber | Self::VanDerPol => vec![f64::NAN; x0.len()],
        }
    }
}

/// What the observer does besides recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ObserverMode {
    /// `Proceed`, `x` untouched.
    Plain,
    /// `ProceedAfterModelChange` every time.
    ModelChange,
    /// Rewrites `x` with the same values (`rewrote_x`, nothing changed).
    RewriteSame,
    /// Rewrites `x`, adding `1e-9` to its first element.
    RewriteNudge,
    /// `Halt` at the first observation at or after this time.
    HaltAt(f64),
}

/// A recording problem.
#[derive(Clone, Debug)]
pub struct Recorder {
    pub rhs: Rhs,
    pub mode: ObserverMode,
    /// Return an error from the first derivative call at `t > fail_after`.
    pub fail_after: Option<f64>,
    /// Times of every derivative call, in order.
    pub calls: Vec<f64>,
    /// Every observation `(t, x)`.
    pub observed: Vec<(f64, Vec<f64>)>,
    /// Every attempt `(t, h, error ratio, accepted, x_new)`.
    pub attempts: Vec<(f64, f64, f64, bool, Vec<f64>)>,
    /// Index into `calls` at each observation (to order derivative calls and observations).
    pub calls_at_observe: Vec<usize>,
}

impl Recorder {
    pub fn new(rhs: Rhs) -> Self {
        Self {
            rhs,
            mode: ObserverMode::Plain,
            fail_after: None,
            calls: Vec::new(),
            observed: Vec::new(),
            attempts: Vec::new(),
            calls_at_observe: Vec::new(),
        }
    }

    pub fn with_mode(mut self, mode: ObserverMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn observed_times(&self) -> Vec<f64> {
        self.observed.iter().map(|(t, _)| *t).collect()
    }
}

impl OdeProblem for Recorder {
    type Error = DynError;

    fn derivative(&mut self, x: &[f64], t: f64, dxdt: &mut [f64]) -> Result<(), DynError> {
        self.calls.push(t);
        if self.fail_after.is_some_and(|f| t > f) {
            return Err(DynError::InvalidConfiguration(format!("deliberate failure at t = {t}")));
        }
        self.rhs.eval(x, dxdt);
        Ok(())
    }

    fn observe(&mut self, x: &mut [f64], t: f64) -> Result<Observation, DynError> {
        self.observed.push((t, x.to_vec()));
        self.calls_at_observe.push(self.calls.len());
        let (verdict, rewrote_x) = match self.mode {
            ObserverMode::Plain => (Verdict::Proceed, false),
            ObserverMode::ModelChange => (Verdict::ProceedAfterModelChange, false),
            ObserverMode::RewriteSame => (Verdict::Proceed, true),
            ObserverMode::RewriteNudge => {
                if let Some(v) = x.first_mut() {
                    *v += 1e-9;
                }
                (Verdict::Proceed, true)
            }
            ObserverMode::HaltAt(h) if t >= h => (Verdict::Halt, false),
            ObserverMode::HaltAt(_) => (Verdict::Proceed, false),
        };
        Ok(Observation { verdict, rewrote_x })
    }

    fn on_attempt(&mut self, a: &Attempt<'_>) {
        self.attempts
            .push((a.t, a.h, a.error_ratio, a.accepted, a.x_new.to_vec()));
    }
}

/// Bit patterns, for exact comparisons that treat NaN payloads and -0.0 as values.
pub fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// Largest `|a - b|`.
pub fn max_abs_diff(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}
