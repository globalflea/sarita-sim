// Copyright (c) 2026 the Sarita project authors
//
// Derived from PySim (https://github.com/aldebjer/pysim),
// Copyright (c) 2014-2016, SSPA Sweden AB, BSD-3-Clause (LICENSES/pysim.txt).
// Changed: ported from C++ and Python to Swift, and from Swift to Rust; defects fixed, snapshots and typed errors added.

//! The behaviour trait a model implements ([`Dynamics`], Swift `open class SimSystem` overrides), the metadata-only
//! subclass wrapper ([`Variant`]), the hook-forwarding macro for
//! subclasses that override some hooks ([`forward_dynamics!`](crate::forward_dynamics)), and the leaf itself
//! ([`LeafSystem`]).

use std::any::Any;

use crate::error::DynError;
use crate::leaf::LeafData;

/// Module name of the C++ default system collection (Swift `systemModuleName` default).
pub const DEFAULT_MODULE: &str = "pysim.systems.defaultsystemcollection1";
/// Module name of the Python system collection.
pub const PYTHON_MODULE: &str = "pysim.systems.python_systems";

/// Behaviour of a leaf system. Every hook gets the leaf's own [`LeafData`] and nothing else; the engine propagates
/// connections between hooks. Defaults do nothing, like the empty `open func`s of Swift `SimSystem`. Hooks return
/// `Result` (Swift's cannot fail and swallow write errors with `try?`); library systems never fail with their own
/// handles. `Any` lets tests and tools read model-private fields by downcast ([`LeafSystem::behaviour`]).
pub trait Dynamics: Any + Send {
    /// Registered type name (Swift `systemTypeName`).
    fn type_name(&self) -> &str;
    /// Module namespace (Swift `systemModuleName`).
    fn module_name(&self) -> &str {
        DEFAULT_MODULE
    }
    /// Once before the first run that includes the system.
    fn pre_sim(&mut self, _data: &mut LeafData) -> Result<(), DynError> {
        Ok(())
    }
    /// Before each model evaluation (continuous) or discrete update.
    fn pre_step(&mut self, _data: &mut LeafData) -> Result<(), DynError> {
        Ok(())
    }
    /// Evaluates derivatives and outputs at `time` (continuous) or next states and outputs (discrete).
    fn do_step(&mut self, _data: &mut LeafData, _time: f64) -> Result<(), DynError> {
        Ok(())
    }
    /// After each observed sample.
    fn post_step(&mut self, _data: &mut LeafData) -> Result<(), DynError> {
        Ok(())
    }
    /// Once at the end of each run.
    fn finally(&mut self, _data: &mut LeafData) -> Result<(), DynError> {
        Ok(())
    }
}

/// Swift's plain `SimSystem()`: no behaviour; variables are registered on its data by the caller.
#[derive(Clone, Copy, Debug, Default)]
pub struct BareSystem;

impl BareSystem {
    /// Registers nothing.
    pub fn build(_d: &mut LeafData) -> Self {
        Self
    }
}

impl Dynamics for BareSystem {
    fn type_name(&self) -> &str {
        "SimSystem" // Swift `String(describing: type(of: self))`
    }
}

/// Implements the hooks named in the list by forwarding to field `$base`, inside an `impl Dynamics for …` block:
/// the code Swift subclasses inherit implicitly.
///
/// ```text
/// impl Dynamics for PreStepTestSystemCpp {
///     fn type_name(&self) -> &str { "PreStepTestSystem" }
///     fn pre_step(&mut self, d: &mut LeafData) -> Result<(), DynError> { /* override */ Ok(()) }
///     sarita_sim_dynamics::forward_dynamics!(base => do_step, post_step);
/// }
/// ```
#[macro_export]
macro_rules! forward_dynamics {
    ($base:ident => $($hook:ident),* $(,)?) => { $( $crate::forward_dynamics!(@one $base $hook); )* };
    (@one $base:ident do_step) => {
        fn do_step(&mut self, d: &mut $crate::LeafData, time: f64) -> Result<(), $crate::DynError> {
            self.$base.do_step(d, time)
        }
    };
    (@one $base:ident $hook:ident) => {
        fn $hook(&mut self, d: &mut $crate::LeafData) -> Result<(), $crate::DynError> {
            self.$base.$hook(d)
        }
    };
}

/// A base model registered under another name: Swift's metadata-only subclasses (`PyVanDerPol: VanDerPol`,
/// `PythonAdder: Adder`). Subclasses that also override a hook are a struct holding the base.
pub struct Variant<B> {
    /// The model whose hooks run.
    pub base: B,
    type_name: &'static str,
    module_name: &'static str,
}

impl<B: Dynamics> Variant<B> {
    /// `base` under `type_name` in `module_name`.
    pub fn new(base: B, type_name: &'static str, module_name: &'static str) -> Self {
        Self {
            base,
            type_name,
            module_name,
        }
    }
}

impl<B: Dynamics> Dynamics for Variant<B> {
    fn type_name(&self) -> &str {
        self.type_name
    }
    fn module_name(&self) -> &str {
        self.module_name
    }
    forward_dynamics!(base => pre_sim, pre_step, do_step, post_step, finally);
}

/// Lifecycle phase the engine runs on a leaf.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Phase {
    PreSim,
    PreStep,
    DoStep(f64),
    PostStep,
    Finally,
}

/// A leaf system: its data and its behaviour. A plain value until it is inserted into a [`crate::Model`].
pub struct LeafSystem {
    data: LeafData,
    behaviour: Box<dyn Dynamics>,
}

impl LeafSystem {
    /// Builds a leaf: `build` registers the variables on fresh data and returns the behaviour holding the handles
    /// (Swift `init()`; `build` runs once and is not kept).
    pub fn new<D: Dynamics>(build: impl FnOnce(&mut LeafData) -> D) -> Self {
        let mut data = LeafData::default();
        let behaviour = Box::new(build(&mut data));
        Self { data, behaviour }
    }

    /// Builds a leaf whose construction can fail (a subclass writing to its base's variables).
    pub fn try_new<D: Dynamics>(build: impl FnOnce(&mut LeafData) -> Result<D, DynError>) -> Result<Self, DynError> {
        let mut data = LeafData::default();
        let behaviour = Box::new(build(&mut data)?);
        Ok(Self { data, behaviour })
    }

    /// The leaf's data.
    pub fn data(&self) -> &LeafData {
        &self.data
    }

    /// The leaf's data, mutably (set inputs, states or parameters before or between runs).
    pub fn data_mut(&mut self) -> &mut LeafData {
        &mut self.data
    }

    /// Registered type name of the behaviour.
    pub fn type_name(&self) -> &str {
        self.behaviour.type_name()
    }

    /// Module name of the behaviour.
    pub fn module_name(&self) -> &str {
        self.behaviour.module_name()
    }

    /// The behaviour as its concrete type, if it is a `T` (model-private fields, Swift's `as?`).
    pub fn behaviour<T: Dynamics>(&self) -> Option<&T> {
        let any: &dyn Any = self.behaviour.as_ref();
        any.downcast_ref::<T>()
    }

    /// The behaviour as its concrete type, mutably.
    pub fn behaviour_mut<T: Dynamics>(&mut self) -> Option<&mut T> {
        let any: &mut dyn Any = self.behaviour.as_mut();
        any.downcast_mut::<T>()
    }

    /// Runs `pre_sim` standalone (Swift `preSim()` on an unplaced system).
    pub fn pre_sim(&mut self) -> Result<(), DynError> {
        self.run(Phase::PreSim)
    }

    /// Runs `pre_step` standalone.
    pub fn pre_step(&mut self) -> Result<(), DynError> {
        self.run(Phase::PreStep)
    }

    /// Evaluates `do_step` standalone (Swift `evaluateDer` / `doStep(time:)`).
    pub fn do_step(&mut self, time: f64) -> Result<(), DynError> {
        self.run(Phase::DoStep(time))
    }

    /// Runs `post_step` standalone.
    pub fn post_step(&mut self) -> Result<(), DynError> {
        self.run(Phase::PostStep)
    }

    pub(crate) fn run(&mut self, phase: Phase) -> Result<(), DynError> {
        let (b, d) = (&mut self.behaviour, &mut self.data);
        match phase {
            Phase::PreSim => b.pre_sim(d),
            Phase::PreStep => b.pre_step(d),
            Phase::DoStep(t) => b.do_step(d, t),
            Phase::PostStep => b.post_step(d),
            Phase::Finally => b.finally(d),
        }
    }
}
