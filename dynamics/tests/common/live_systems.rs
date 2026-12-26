// Copyright (c) 2026 the Sarita project authors

//! Swift's run-loop regression systems, with their model-private fields public for the downcast reads of the ported
//! tests.

use sarita_sim_dynamics::{DynError, Dynamics, LeafData, VarRef};

/// `SwitchedRateSystem`: `x' = rate · gain[0]`; the first `postStep()` at
/// `t ≥ 0.45` doubles the input `rate` or the parameter `gain`.
pub struct SwitchedRateSystem {
    pub to_parameter: bool,
    pub switch_time: Option<f64>,
    last_step_time: f64,
    x: VarRef,
    dx: VarRef,
    rate: VarRef,
}

impl SwitchedRateSystem {
    pub fn build(to_parameter: bool, d: &mut LeafData) -> Self {
        let (x, dx) = d.state("x", "dx", 0.0, "No Description");
        let rate = d.input("rate", 1.0, "No Description");
        d.pars.register_vector("gain", &[1.0], "");
        Self {
            to_parameter,
            switch_time: None,
            last_step_time: 0.0,
            x,
            dx,
            rate,
        }
    }

    pub fn exact_solution(&self, t: f64) -> f64 {
        match self.switch_time {
            Some(ts) if t > ts => ts + 2.0 * (t - ts),
            _ => t,
        }
    }

    pub fn state(&self) -> VarRef {
        self.x
    }
}

impl Dynamics for SwitchedRateSystem {
    fn type_name(&self) -> &str {
        "SwitchedRateSystem"
    }

    fn do_step(&mut self, d: &mut LeafData, time: f64) -> Result<(), DynError> {
        self.last_step_time = time;
        let gain = d.pars.get_vector("gain")?.first().copied().unwrap_or(f64::NAN);
        d.ders.set(self.dx, d.inputs.get(self.rate) * gain)
    }

    fn post_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        if self.switch_time.is_some() || self.last_step_time < 0.45 {
            return Ok(());
        }
        self.switch_time = Some(self.last_step_time);
        if self.to_parameter {
            d.pars.set_vector("gain", &[2.0])
        } else {
            d.inputs.set(self.rate, 2.0)
        }
    }
}

/// What `TaggingDecay.postStep()` writes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PostStepWrite {
    None,
    SameValue,
    NewValue,
}

/// `TaggingDecay`: `x' = −x`, counting `doStep` calls.
pub struct TaggingDecay {
    pub write: PostStepWrite,
    pub do_step_calls: usize,
    x: VarRef,
    dx: VarRef,
    tag: VarRef,
}

impl TaggingDecay {
    pub fn build(write: PostStepWrite, d: &mut LeafData) -> Self {
        let (x, dx) = d.state("x", "dx", 1.0, "No Description");
        let tag = d.output("tag", 0.0, "No description");
        Self {
            write,
            do_step_calls: 0,
            x,
            dx,
            tag,
        }
    }
}

impl Dynamics for TaggingDecay {
    fn type_name(&self) -> &str {
        "TaggingDecay"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        self.do_step_calls += 1;
        d.ders.set(self.dx, -d.states.get(self.x))
    }

    fn post_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        match self.write {
            PostStepWrite::None => Ok(()),
            PostStepWrite::SameValue => d.outputs.set(self.tag, 0.0),
            PostStepWrite::NewValue => d.outputs.set(self.tag, d.outputs.get(self.tag) + 1.0),
        }
    }
}

/// `MatrixODESystem`: `dM/dt = [[1, 2], [3, 4]]`.
pub struct MatrixOdeSystem {
    dm: VarRef,
}

impl MatrixOdeSystem {
    pub fn build(d: &mut LeafData) -> Self {
        let (_, dm) = d.state_matrix("M", "dM", (2, 2), &[vec![0.0, 0.0], vec![0.0, 0.0]], "No Description");
        Self { dm }
    }
}

impl Dynamics for MatrixOdeSystem {
    fn type_name(&self) -> &str {
        "MatrixODESystem"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        d.ders.set_matrix_rows(self.dm, &[[1.0, 2.0], [3.0, 4.0]])
    }
}

/// `WatchdogClock`: `x' = 1`, `x(0) = 0`; every `postStep()` counts an
/// observation into output `observations`, so a watcher can stop a run that would never reach its end.
pub struct WatchdogClock {
    pub observations: u64,
    pub x: VarRef,
    dx: VarRef,
    out: VarRef,
}

impl WatchdogClock {
    /// Swift `observationLimit`.
    pub const OBSERVATION_LIMIT: f64 = 10_000.0;

    pub fn build(d: &mut LeafData) -> Self {
        let (x, dx) = d.state("x", "dx", 0.0, "No Description");
        let out = d.output("observations", 0.0, "No Description");
        Self {
            observations: 0,
            x,
            dx,
            out,
        }
    }
}

impl Dynamics for WatchdogClock {
    fn type_name(&self) -> &str {
        "WatchdogClock"
    }

    fn do_step(&mut self, d: &mut LeafData, _time: f64) -> Result<(), DynError> {
        d.ders.set(self.dx, 1.0)
    }

    fn post_step(&mut self, d: &mut LeafData) -> Result<(), DynError> {
        self.observations += 1;
        d.outputs.set(self.out, self.observations as f64)
    }
}
