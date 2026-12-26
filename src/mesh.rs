// Copyright (c) 2026 the Sarita project authors

//! An in-memory network: per-link latency, jitter and loss, and partitions between groups of nodes.
//!
//! The mesh is a plain value owned by whoever runs the simulation; routing a packet is a pure function of the
//! mesh, the send time and the oracle, so the same seed gives the same arrivals.

use crate::choice::{ChoiceError, ChoiceKind, ChoiceOracle, ChoicePoint};
use crate::time::VirtualTime;
use sarita_core::algorithms::Distribution;
use std::collections::{BTreeMap, BTreeSet};

/// Characteristics of a link between two nodes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkProperties {
    /// Propagation latency of the link.
    pub base_latency: VirtualTime,
    /// Standard deviation of the Gaussian jitter added to the latency.
    pub jitter_std_dev: VirtualTime,
    drop_rate: f64,
}

impl LinkProperties {
    /// A link with the given latency, jitter and drop probability. The probability is clamped to `[0, 1]`; a value
    /// that is not a number counts as 0.
    #[must_use]
    pub fn new(base_latency: VirtualTime, jitter_std_dev: VirtualTime, drop_rate: f64) -> Self {
        let drop_rate = if drop_rate.is_nan() {
            0.0
        } else {
            drop_rate.clamp(0.0, 1.0)
        };
        Self {
            base_latency,
            jitter_std_dev,
            drop_rate,
        }
    }

    /// The probability that a packet on this link is lost, in `[0, 1]`.
    #[must_use]
    pub fn drop_rate(&self) -> f64 {
        self.drop_rate
    }

    /// Routes a packet sent at `sent_at` over this link from `from` to `to`, for a caller that already has the
    /// link's properties and no partition to check. Same draws and choice point as [`VirtualMesh::route`], which
    /// delegates here after its partition check.
    ///
    /// The drop decision is a [`ChoiceKind::MeshDrop`] choice point at site `"<from>-><to>"` (outcome 1 = drop); a
    /// drop rate of 0 or 1 makes no choice. The draws are the same whatever the outcome: one for the drop decision
    /// when the rate is above 0, then two for the jitter when the packet survives and the jitter deviation is at
    /// least one microsecond (Swift draws only when `jitterStdDev.microseconds > 0`).
    ///
    /// Jitter is rounded to whole microseconds and the total delay is never negative.
    pub fn route(
        &self,
        from: &str,
        to: &str,
        sent_at: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routing, ChoiceError> {
        let point = ChoicePoint::new(ChoiceKind::MeshDrop, format!("{from}->{to}"), 2);
        if oracle.choose_bernoulli(&point, self.drop_rate)? {
            return Ok(Routing::Undelivered(Undelivered::Dropped));
        }
        Ok(Routing::Delivered(
            sent_at.saturating_add(self.delay(oracle)),
        ))
    }

    fn delay(&self, oracle: &mut dyn ChoiceOracle) -> VirtualTime {
        if self.jitter_std_dev.as_micros() == 0 {
            return self.base_latency;
        }
        let jitter_seconds =
            Distribution::normal(0.0, self.jitter_std_dev.as_secs_f64(), oracle.generator());
        let jitter_micros = (jitter_seconds * 1_000_000.0).round();
        if !jitter_micros.is_finite() {
            return self.base_latency;
        }
        // i128 holds any u64 latency plus any f64 that fits the range check below.
        let jitter_nanos = if jitter_micros.abs() < 9.0e18 {
            (jitter_micros as i128) * 1_000
        } else {
            0
        };
        let total = i128::from(self.base_latency.ticks()) + jitter_nanos;
        VirtualTime::from_ticks(u64::try_from(total.max(0)).unwrap_or(u64::MAX))
    }
}

impl Default for LinkProperties {
    /// 10 ms latency, no jitter, no loss.
    fn default() -> Self {
        Self::new(VirtualTime::from_ticks(10_000_000), VirtualTime::ZERO, 0.0)
    }
}

/// Why a packet did not get a delivery time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undelivered {
    /// An active partition separates the two nodes.
    Partitioned,
    /// The link lost the packet.
    Dropped,
}

/// What routing a packet produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Routing {
    /// The packet arrives at this time.
    Delivered(VirtualTime),
    /// The packet does not arrive.
    Undelivered(Undelivered),
}

impl Routing {
    /// The arrival time, if the packet is delivered.
    #[must_use]
    pub fn arrival(self) -> Option<VirtualTime> {
        match self {
            Self::Delivered(at) => Some(at),
            Self::Undelivered(_) => None,
        }
    }
}

/// The links, the default link and the active partitions of a simulated network.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VirtualMesh {
    links: BTreeMap<(String, String), LinkProperties>,
    /// Properties of every link that was not set explicitly.
    pub default_link: LinkProperties,
    partitions: Vec<(BTreeSet<String>, BTreeSet<String>)>,
}

impl VirtualMesh {
    /// A mesh where every link has `default_link`'s properties.
    #[must_use]
    pub fn new(default_link: LinkProperties) -> Self {
        Self {
            links: BTreeMap::new(),
            default_link,
            partitions: Vec::new(),
        }
    }

    /// Sets the properties of the directed link from `from` to `to`.
    pub fn set_link(&mut self, from: &str, to: &str, properties: LinkProperties) {
        self.links
            .insert((from.to_owned(), to.to_owned()), properties);
    }

    /// Sets the same properties in both directions between two nodes.
    pub fn set_bidirectional_link(&mut self, a: &str, b: &str, properties: LinkProperties) {
        self.set_link(a, b, properties);
        self.set_link(b, a, properties);
    }

    /// The properties of the directed link from `from` to `to`.
    #[must_use]
    pub fn link(&self, from: &str, to: &str) -> LinkProperties {
        self.links
            .get(&(from.to_owned(), to.to_owned()))
            .copied()
            .unwrap_or(self.default_link)
    }

    /// Cuts every path between a node of `group_a` and a node of `group_b`, in both directions.
    pub fn partition<A, B>(&mut self, group_a: A, group_b: B)
    where
        A: IntoIterator<Item = String>,
        B: IntoIterator<Item = String>,
    {
        self.partitions
            .push((group_a.into_iter().collect(), group_b.into_iter().collect()));
    }

    /// Removes every partition.
    pub fn heal_partitions(&mut self) {
        self.partitions.clear();
    }

    /// Whether an active partition separates `from` and `to`.
    #[must_use]
    pub fn is_partitioned(&self, from: &str, to: &str) -> bool {
        self.partitions.iter().any(|(a, b)| {
            (a.contains(from) && b.contains(to)) || (b.contains(from) && a.contains(to))
        })
    }

    /// Routes a packet sent at `sent_at`: when it arrives, or why it does not.
    ///
    /// A partition makes no choice and no draw; otherwise this is [`LinkProperties::route`] on the link's
    /// properties (drop choice at site `"<from>-><to>"`, then jitter).
    pub fn route(
        &self,
        from: &str,
        to: &str,
        sent_at: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routing, ChoiceError> {
        if self.is_partitioned(from, to) {
            return Ok(Routing::Undelivered(Undelivered::Partitioned));
        }
        self.link(from, to).route(from, to, sent_at, oracle)
    }
}
