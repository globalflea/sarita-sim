// Copyright (c) 2026 the Sarita project authors

//! Typed packets sent across the [`VirtualMesh`], and their deliveries.

use crate::choice::{ChoiceError, ChoiceOracle};
use crate::mesh::{Routing, Undelivered, VirtualMesh};
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};

/// A packet sent from one node to another (Swift `SimulatedPacket`). The id is an integer from the caller or from
/// a [`PacketIds`] counter, never a random value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulatedPacket<P> {
    /// The packet's id.
    pub id: u64,
    /// The sending node.
    pub source: String,
    /// The receiving node.
    pub destination: String,
    /// When it was sent.
    pub sent_at: VirtualTime,
    /// What it carries.
    pub payload: P,
}

impl<P> SimulatedPacket<P> {
    /// A packet with the given id.
    pub fn new(
        id: u64,
        source: impl Into<String>,
        destination: impl Into<String>,
        sent_at: VirtualTime,
        payload: P,
    ) -> Self {
        Self {
            id,
            source: source.into(),
            destination: destination.into(),
            sent_at,
            payload,
        }
    }
}

/// A counter of packet ids: 1, 2, 3, … (saturating at `u64::MAX`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PacketIds {
    last: u64,
}

impl PacketIds {
    /// A counter whose first id is 1.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next id.
    pub fn next_id(&mut self) -> u64 {
        self.last = self.last.saturating_add(1);
        self.last
    }

    /// A packet with the next id.
    pub fn packet<P>(
        &mut self,
        source: impl Into<String>,
        destination: impl Into<String>,
        sent_at: VirtualTime,
        payload: P,
    ) -> SimulatedPacket<P> {
        SimulatedPacket::new(self.next_id(), source, destination, sent_at, payload)
    }
}

/// A packet with its arrival time (Swift `ScheduledDelivery`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledDelivery<P> {
    /// The packet.
    pub packet: SimulatedPacket<P>,
    /// When it arrives at its destination.
    pub arrival: VirtualTime,
}

/// What transmitting a packet produced: its delivery, or why it does not arrive (with the packet back).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transmission<P> {
    /// The packet arrives.
    Delivered(ScheduledDelivery<P>),
    /// The packet does not arrive.
    Undelivered {
        /// The packet.
        packet: SimulatedPacket<P>,
        /// Why.
        reason: Undelivered,
    },
}

impl<P> Transmission<P> {
    /// The delivery, if the packet arrives.
    #[must_use]
    pub fn delivery(self) -> Option<ScheduledDelivery<P>> {
        match self {
            Self::Delivered(delivery) => Some(delivery),
            Self::Undelivered { .. } => None,
        }
    }
}

impl VirtualMesh {
    /// Transmits `packet` (Swift `transmit(packet:oracle:)`): [`VirtualMesh::route`] from its source to its
    /// destination at its send time, with exactly `route`'s choice points and draws.
    pub fn transmit<P>(
        &self,
        packet: SimulatedPacket<P>,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Transmission<P>, ChoiceError> {
        let routing = self.route(&packet.source, &packet.destination, packet.sent_at, oracle)?;
        Ok(match routing {
            Routing::Delivered(arrival) => {
                Transmission::Delivered(ScheduledDelivery { packet, arrival })
            }
            Routing::Undelivered(reason) => Transmission::Undelivered { packet, reason },
        })
    }
}
