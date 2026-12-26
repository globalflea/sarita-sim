// Copyright (c) 2026 the Sarita project authors

//! Snapshot and restore of a resource, for keyframes. The snapshot holds the integrals and the last update time,
//! so a restore (also a rewind) continues the integrals exactly.

use super::resource::{Lease, QueueKey};
use super::{RequesterId, ResourceError, SimulationResource};
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// An active lease in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveLease {
    /// The holder.
    pub requester: RequesterId,
    /// When its service started.
    pub service_start: VirtualTime,
    /// When it asked for the resource.
    pub arrival: VirtualTime,
}

/// A waiting request in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedRequest {
    /// The requester.
    pub requester: RequesterId,
    /// Its priority (lower first).
    pub priority: i64,
    /// When it asked for the resource.
    pub arrival: VirtualTime,
}

/// The whole state of a [`SimulationResource`] (Swift `SimulationResource.Snapshot`). The integrals are stored as
/// bit patterns ([`crate::exact`]), so NaN, ±∞ and −0.0 survive JSON. Holders are listed by requester id, the
/// queue in grant order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceSnapshot {
    /// The resource's name.
    pub id: String,
    /// The number of servers.
    pub capacity: usize,
    /// The active leases, by requester id.
    pub active_holders: Vec<ActiveLease>,
    /// The waiting requests, in grant order.
    pub wait_queue: Vec<QueuedRequest>,
    /// The time the integrals were last brought up to date.
    pub last_update_time: VirtualTime,
    /// `∫ Q dt` in µs units.
    #[serde(with = "crate::exact")]
    pub queue_time_integral_micros: f64,
    /// `∫ S dt` in µs units.
    #[serde(with = "crate::exact")]
    pub server_time_integral_micros: f64,
    /// Requests so far.
    pub total_requests: u64,
    /// Releases so far.
    pub total_serviced: u64,
    /// Total queue wait of the requests granted from the queue.
    pub total_wait_time: VirtualTime,
    /// Total service time of the released leases.
    pub total_service_time: VirtualTime,
}

impl SimulationResource {
    /// The resource's whole state.
    #[must_use]
    pub fn snapshot(&self) -> ResourceSnapshot {
        let active_holders = self
            .holders
            .iter()
            .map(|(requester, lease)| ActiveLease {
                requester: *requester,
                service_start: lease.service_start,
                arrival: lease.arrival,
            })
            .collect();
        let wait_queue = self
            .queue
            .iter()
            .map(|(key, requester)| QueuedRequest {
                requester: *requester,
                priority: key.0,
                arrival: key.1,
            })
            .collect();
        ResourceSnapshot {
            id: self.id.clone(),
            capacity: self.capacity,
            active_holders,
            wait_queue,
            last_update_time: self.last_update_time,
            queue_time_integral_micros: self.queue_integral_micros,
            server_time_integral_micros: self.server_integral_micros,
            total_requests: self.total_requests,
            total_serviced: self.total_serviced,
            total_wait_time: self.total_wait_time,
            total_service_time: self.total_service_time,
        }
    }

    /// A resource in the snapshot's state. `InvalidSnapshot` for a state no resource could reach (see
    /// [`SimulationResource::restore`]).
    pub fn from_snapshot(snapshot: &ResourceSnapshot) -> Result<Self, ResourceError> {
        let mut resource = Self::new(snapshot.id.clone(), snapshot.capacity)?;
        resource.restore(snapshot)?;
        Ok(resource)
    }

    /// Replaces the state with the snapshot's, forwards or backwards in time (an explicit rewind), integrals and
    /// last update time included. The integrals are taken as they are (any bit pattern).
    ///
    /// `InvalidSnapshot`, leaving the resource unchanged, when the snapshot is of another resource (id or capacity
    /// differ; Swift keeps its own and restores the rest) or is inconsistent: more holders than servers, a queue
    /// while a server is free, a requester twice, a queue out of grant order, a lease or arrival after the last
    /// update or a service start before its arrival, or `total_requests != total_serviced + holders + queued`.
    pub fn restore(&mut self, snapshot: &ResourceSnapshot) -> Result<(), ResourceError> {
        if snapshot.id != self.id || snapshot.capacity != self.capacity {
            return Err(invalid(format!(
                "snapshot of resource '{}' (capacity {}) restored into '{}' (capacity {})",
                snapshot.id, snapshot.capacity, self.id, self.capacity
            )));
        }
        validate(snapshot)?;
        let mut holders = BTreeMap::new();
        for lease in &snapshot.active_holders {
            let value = Lease {
                service_start: lease.service_start,
                arrival: lease.arrival,
            };
            holders.insert(lease.requester, value);
        }
        let mut queue: BTreeMap<QueueKey, RequesterId> = BTreeMap::new();
        let mut queued = BTreeMap::new();
        for (sequence, request) in (0u64..).zip(&snapshot.wait_queue) {
            let key = (request.priority, request.arrival, sequence);
            queue.insert(key, request.requester);
            queued.insert(request.requester, key);
        }
        self.next_sequence = queue.len() as u64;
        self.holders = holders;
        self.queue = queue;
        self.queued = queued;
        self.last_update_time = snapshot.last_update_time;
        self.queue_integral_micros = snapshot.queue_time_integral_micros;
        self.server_integral_micros = snapshot.server_time_integral_micros;
        self.total_requests = snapshot.total_requests;
        self.total_serviced = snapshot.total_serviced;
        self.total_wait_time = snapshot.total_wait_time;
        self.total_service_time = snapshot.total_service_time;
        Ok(())
    }
}

fn invalid(message: String) -> ResourceError {
    ResourceError::InvalidSnapshot(message)
}

fn validate(snapshot: &ResourceSnapshot) -> Result<(), ResourceError> {
    let holders = snapshot.active_holders.len();
    let waiting = snapshot.wait_queue.len();
    if holders > snapshot.capacity {
        return Err(invalid(format!(
            "{holders} holders for {} servers",
            snapshot.capacity
        )));
    }
    if waiting > 0 && holders < snapshot.capacity {
        return Err(invalid(format!("{waiting} waiting while a server is free")));
    }
    let now = snapshot.last_update_time;
    let mut seen = BTreeSet::new();
    for lease in &snapshot.active_holders {
        if !seen.insert(lease.requester) {
            return Err(invalid(format!("{} appears twice", lease.requester)));
        }
        if lease.service_start < lease.arrival || lease.service_start > now {
            return Err(invalid(format!(
                "lease of {} is not within [arrival, last update]",
                lease.requester
            )));
        }
    }
    for request in &snapshot.wait_queue {
        if !seen.insert(request.requester) {
            return Err(invalid(format!("{} appears twice", request.requester)));
        }
        if request.arrival > now {
            return Err(invalid(format!(
                "{} arrives after the last update",
                request.requester
            )));
        }
    }
    let in_order = snapshot
        .wait_queue
        .windows(2)
        .all(|pair| (pair[0].priority, pair[0].arrival) <= (pair[1].priority, pair[1].arrival));
    if !in_order {
        return Err(invalid("wait queue is not in grant order".to_string()));
    }
    let in_system = (holders as u64).saturating_add(waiting as u64);
    if snapshot.total_serviced.checked_add(in_system) != Some(snapshot.total_requests) {
        return Err(invalid(format!(
            "{} requests but {} serviced and {in_system} in the system",
            snapshot.total_requests, snapshot.total_serviced
        )));
    }
    Ok(())
}
