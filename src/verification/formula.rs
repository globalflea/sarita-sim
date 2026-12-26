// Copyright (c) 2026 the Sarita project authors

//! Temporal formulas over a finite trace.

use super::property::SimProperty;
use crate::time::VirtualTime;
use std::fmt;

/// A linear temporal formula, with optional time windows, over a finite trace of states.
///
/// Strong operators need samples that may lie past the end of the trace: `Next`, `Eventually`, `Until` and
/// `EventuallyWithin` with an unclosed window are *inconclusive* there, never "false". Weak ones (`WeakNext`,
/// `Always`, `WeakUntil`, `AlwaysWithin`) hold over the part observed: a satisfied `Always` on a finite trace means
/// "not violated within the trace", never "verified". Windows are closed intervals `[t, t + d]` in virtual time.
pub enum TemporalFormula<S> {
    /// A state property.
    Atom(SimProperty<S>),
    /// Negation.
    Not(Box<Self>),
    /// Both hold.
    And(Box<Self>, Box<Self>),
    /// At least one holds.
    Or(Box<Self>, Box<Self>),
    /// If the left holds, the right holds.
    Implies(Box<Self>, Box<Self>),
    /// Strong next: holds at the next sample, which must exist.
    Next(Box<Self>),
    /// Weak next: holds at the next sample, or there is none.
    WeakNext(Box<Self>),
    /// Holds at every sample from here on.
    Always(Box<Self>),
    /// Holds at some sample from here on.
    Eventually(Box<Self>),
    /// Strong until: the left holds until the right does, and the right must occur.
    Until(Box<Self>, Box<Self>),
    /// Weak until: the left holds until the right does, or to the end.
    WeakUntil(Box<Self>, Box<Self>),
    /// Holds at every sample in `[t, t + d]`.
    AlwaysWithin(VirtualTime, Box<Self>),
    /// Holds at some sample in `[t, t + d]`.
    EventuallyWithin(VirtualTime, Box<Self>),
}

impl<S> TemporalFormula<S> {
    /// A state property as a formula.
    #[must_use]
    pub fn atom(property: SimProperty<S>) -> Self {
        Self::Atom(property)
    }

    /// `¬f`.
    #[must_use]
    pub fn negated(f: Self) -> Self {
        Self::Not(Box::new(f))
    }

    /// `l ∧ r`.
    #[must_use]
    pub fn and(l: Self, r: Self) -> Self {
        Self::And(Box::new(l), Box::new(r))
    }

    /// `l ∨ r`.
    #[must_use]
    pub fn or(l: Self, r: Self) -> Self {
        Self::Or(Box::new(l), Box::new(r))
    }

    /// `l → r`.
    #[must_use]
    pub fn implies(l: Self, r: Self) -> Self {
        Self::Implies(Box::new(l), Box::new(r))
    }

    /// Strong next.
    #[must_use]
    pub fn next(f: Self) -> Self {
        Self::Next(Box::new(f))
    }

    /// Weak next.
    #[must_use]
    pub fn weak_next(f: Self) -> Self {
        Self::WeakNext(Box::new(f))
    }

    /// `□f`.
    #[must_use]
    pub fn always(f: Self) -> Self {
        Self::Always(Box::new(f))
    }

    /// `◇f`.
    #[must_use]
    pub fn eventually(f: Self) -> Self {
        Self::Eventually(Box::new(f))
    }

    /// `l U r`.
    #[must_use]
    pub fn until(l: Self, r: Self) -> Self {
        Self::Until(Box::new(l), Box::new(r))
    }

    /// `l W r`.
    #[must_use]
    pub fn weak_until(l: Self, r: Self) -> Self {
        Self::WeakUntil(Box::new(l), Box::new(r))
    }

    /// `□[≤d] f`.
    #[must_use]
    pub fn always_within(d: VirtualTime, f: Self) -> Self {
        Self::AlwaysWithin(d, Box::new(f))
    }

    /// `◇[≤d] f`.
    #[must_use]
    pub fn eventually_within(d: VirtualTime, f: Self) -> Self {
        Self::EventuallyWithin(d, Box::new(f))
    }

    /// `□(p → ◇q)`: every `p` is eventually followed by a `q` (Swift's `leadsTo`; the same formula as
    /// [`TemporalFormula::response`] without a deadline).
    #[must_use]
    pub fn leads_to(p: Self, q: Self) -> Self {
        Self::always(Self::implies(p, Self::eventually(q)))
    }

    /// `□(trigger → ◇[≤deadline] response)`, or `□(trigger → ◇response)` without a deadline.
    #[must_use]
    pub fn response(trigger: Self, response: Self, deadline: Option<VirtualTime>) -> Self {
        let answered = match deadline {
            Some(d) => Self::eventually_within(d, response),
            None => Self::eventually(response),
        };
        Self::always(Self::implies(trigger, answered))
    }

    /// Whether the formula looks only a bounded distance ahead (no `Always`, `Eventually`, `Until`, `WeakUntil`).
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        match self {
            Self::Atom(_) => true,
            Self::Not(f)
            | Self::Next(f)
            | Self::WeakNext(f)
            | Self::AlwaysWithin(_, f)
            | Self::EventuallyWithin(_, f) => f.is_bounded(),
            Self::And(l, r) | Self::Or(l, r) | Self::Implies(l, r) => {
                l.is_bounded() && r.is_bounded()
            }
            Self::Always(_) | Self::Eventually(_) | Self::Until(..) | Self::WeakUntil(..) => false,
        }
    }
}

impl<S> Clone for TemporalFormula<S> {
    fn clone(&self) -> Self {
        match self {
            Self::Atom(p) => Self::Atom(p.clone()),
            Self::Not(f) => Self::Not(f.clone()),
            Self::And(l, r) => Self::And(l.clone(), r.clone()),
            Self::Or(l, r) => Self::Or(l.clone(), r.clone()),
            Self::Implies(l, r) => Self::Implies(l.clone(), r.clone()),
            Self::Next(f) => Self::Next(f.clone()),
            Self::WeakNext(f) => Self::WeakNext(f.clone()),
            Self::Always(f) => Self::Always(f.clone()),
            Self::Eventually(f) => Self::Eventually(f.clone()),
            Self::Until(l, r) => Self::Until(l.clone(), r.clone()),
            Self::WeakUntil(l, r) => Self::WeakUntil(l.clone(), r.clone()),
            Self::AlwaysWithin(d, f) => Self::AlwaysWithin(*d, f.clone()),
            Self::EventuallyWithin(d, f) => Self::EventuallyWithin(*d, f.clone()),
        }
    }
}

impl<S> fmt::Display for TemporalFormula<S> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Atom(p) => write!(out, "{p}"),
            Self::Not(f) => write!(out, "¬({f})"),
            Self::And(l, r) => write!(out, "({l} ∧ {r})"),
            Self::Or(l, r) => write!(out, "({l} ∨ {r})"),
            Self::Implies(l, r) => write!(out, "({l} → {r})"),
            Self::Next(f) => write!(out, "◯({f})"),
            Self::WeakNext(f) => write!(out, "◯w({f})"),
            Self::Always(f) => write!(out, "□({f})"),
            Self::Eventually(f) => write!(out, "◇({f})"),
            Self::Until(l, r) => write!(out, "({l} U {r})"),
            Self::WeakUntil(l, r) => write!(out, "({l} W {r})"),
            Self::AlwaysWithin(d, f) => write!(out, "□[≤ {}]({f})", d.clock_string()),
            Self::EventuallyWithin(d, f) => write!(out, "◇[≤ {}]({f})", d.clock_string()),
        }
    }
}

impl<S> fmt::Debug for TemporalFormula<S> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{self}")
    }
}
