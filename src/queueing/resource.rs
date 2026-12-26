// Copyright (c) 2026 the Sarita project authors

//! The capacity-constrained resource (Swift `SimulationResource`) as a plain owned value.

use super::{QueuingMetrics, RequesterId, ResourceError, micros_f64};
use crate::time::VirtualTime;
use std::collections::BTreeMap;

/// Wait-queue order: priority (lower first), arrival time (earlier first), then an insertion counter, so equal
/// priorities and arrivals are first come, first served. This is the order Swift's `insertIntoQueue` builds (a new
/// request goes before the first entry with a higher priority value, or the same priority and a later arrival).
pub(super) type QueueKey = (i64, VirtualTime, u64);

/// An active lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lease {
    pub(super) service_start: VirtualTime,
    pub(super) arrival: VirtualTime,
}

/// A resource with `capacity` servers and a priority wait queue (Kendall M/M/c or G/G/c), with the cumulative
/// statistics and time integrals of Swift's `SimulationResource`.
///
/// Enqueue and dequeue are O(log n) (ordered maps), not Swift's O(n) array shifts. Holders are kept
/// by requester id, so snapshots list them in a deterministic order. Every operation takes the current virtual
/// time; a time before the last update is [`ResourceError::NonMonotonicTime`] and changes nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SimulationResource {
    pub(super) id: String,
    pub(super) capacity: usize,
    pub(super) holders: BTreeMap<RequesterId, Lease>,
    pub(super) queue: BTreeMap<QueueKey, RequesterId>,
    pub(super) queued: BTreeMap<RequesterId, QueueKey>,
    pub(super) next_sequence: u64,
    pub(super) last_update_time: VirtualTime,
    pub(super) queue_integral_micros: f64,
    pub(super) server_integral_micros: f64,
    pub(super) total_requests: u64,
    pub(super) total_serviced: u64,
    pub(super) total_wait_time: VirtualTime,
    pub(super) total_service_time: VirtualTime,
}

impl SimulationResource {
    /// An idle resource with `capacity` servers at time zero; capacity 0 is [`ResourceError::ZeroCapacity`].
    pub fn new(id: impl Into<String>, capacity: usize) -> Result<Self, ResourceError> {
        if capacity == 0 {
            return Err(ResourceError::ZeroCapacity);
        }
        Ok(Self {
            id: id.into(),
            capacity,
            holders: BTreeMap::new(),
            queue: BTreeMap::new(),
            queued: BTreeMap::new(),
            next_sequence: 0,
            last_update_time: VirtualTime::ZERO,
            queue_integral_micros: 0.0,
            server_integral_micros: 0.0,
            total_requests: 0,
            total_serviced: 0,
            total_wait_time: VirtualTime::ZERO,
            total_service_time: VirtualTime::ZERO,
        })
    }

    /// The resource's name.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The number of servers.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The number of occupied servers.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.holders.len()
    }

    /// The number of waiting requests.
    #[must_use]
    pub fn queue_length(&self) -> usize {
        self.queue.len()
    }

    /// The instantaneous utilisation `active / capacity`, in `[0, 1]`.
    #[must_use]
    pub fn utilisation(&self) -> f64 {
        self.holders.len() as f64 / self.capacity as f64
    }

    /// Requests so far (granted or queued).
    #[must_use]
    pub fn total_requests(&self) -> u64 {
        self.total_requests
    }

    /// Releases so far.
    #[must_use]
    pub fn total_serviced(&self) -> u64 {
        self.total_serviced
    }

    /// Queue waits of every request granted from the queue so far.
    #[must_use]
    pub fn total_wait_time(&self) -> VirtualTime {
        self.total_wait_time
    }

    /// Service times of every released lease so far.
    #[must_use]
    pub fn total_service_time(&self) -> VirtualTime {
        self.total_service_time
    }

    /// The time the integrals were last brought up to date.
    #[must_use]
    pub fn last_update_time(&self) -> VirtualTime {
        self.last_update_time
    }

    /// `∫ Q(t) dt` up to [`SimulationResource::last_update_time`], in µs units.
    #[must_use]
    pub fn queue_time_integral_micros(&self) -> f64 {
        self.queue_integral_micros
    }

    /// `∫ S(t) dt` up to [`SimulationResource::last_update_time`], in µs units.
    #[must_use]
    pub fn server_time_integral_micros(&self) -> f64 {
        self.server_integral_micros
    }

    /// Whether `requester` holds a server.
    #[must_use]
    pub fn is_holding(&self, requester: RequesterId) -> bool {
        self.holders.contains_key(&requester)
    }

    /// Whether `requester` waits in the queue.
    #[must_use]
    pub fn is_waiting(&self, requester: RequesterId) -> bool {
        self.queued.contains_key(&requester)
    }

    /// The holders, by requester id.
    pub fn holders(&self) -> impl Iterator<Item = RequesterId> + '_ {
        self.holders.keys().copied()
    }

    /// The waiting requesters, in the order they will be granted.
    pub fn waiting(&self) -> impl Iterator<Item = RequesterId> + '_ {
        self.queue.values().copied()
    }

    /// [`SimulationResource::request_with_priority`] with priority 0 (Swift's default).
    pub fn request(
        &mut self,
        requester: RequesterId,
        at: VirtualTime,
    ) -> Result<bool, ResourceError> {
        self.request_with_priority(requester, 0, at)
    }

    /// Requests a server at `at`: `true` if granted at once, `false` if queued. Among waiting requests the lowest
    /// `priority` value goes first, then the earliest arrival, then the first to ask.
    ///
    /// Errors (nothing changes): `NonMonotonicTime` for a time before the last update, `AlreadyPresent` if the
    /// requester already holds or waits.
    pub fn request_with_priority(
        &mut self,
        requester: RequesterId,
        priority: i64,
        at: VirtualTime,
    ) -> Result<bool, ResourceError> {
        self.check_time(at)?;
        if self.is_holding(requester) || self.is_waiting(requester) {
            return Err(ResourceError::AlreadyPresent(requester));
        }
        self.update_integrals(at);
        self.total_requests = self.total_requests.saturating_add(1);
        if self.holders.len() < self.capacity {
            let lease = Lease {
                service_start: at,
                arrival: at,
            };
            self.holders.insert(requester, lease);
            return Ok(true);
        }
        let key = (priority, at, self.next_sequence);
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.queue.insert(key, requester);
        self.queued.insert(requester, key);
        Ok(false)
    }

    /// Releases `requester`'s server at `at` and grants it to the head of the queue, whose id is returned
    /// (`None` if nobody waits).
    ///
    /// Errors (nothing changes): `NonMonotonicTime`, `NotHolder` (also for a requester that only waits), and
    /// `TimeOverflow` if a cumulative time would not fit.
    pub fn release(
        &mut self,
        requester: RequesterId,
        at: VirtualTime,
    ) -> Result<Option<RequesterId>, ResourceError> {
        self.check_time(at)?;
        let lease = *self
            .holders
            .get(&requester)
            .ok_or(ResourceError::NotHolder(requester))?;
        let service = at
            .checked_sub(lease.service_start)
            .map_err(|_| ResourceError::TimeOverflow)?;
        let total_service = self
            .total_service_time
            .checked_add(service)
            .map_err(|_| ResourceError::TimeOverflow)?;
        let next = self.queue.first_key_value().map(|(key, id)| (*key, *id));
        let total_wait = match next {
            Some((key, _)) => at
                .checked_sub(key.1)
                .and_then(|wait| self.total_wait_time.checked_add(wait))
                .map_err(|_| ResourceError::TimeOverflow)?,
            None => self.total_wait_time,
        };

        self.update_integrals(at);
        self.holders.remove(&requester);
        self.total_serviced = self.total_serviced.saturating_add(1);
        self.total_service_time = total_service;
        let Some((key, next_id)) = next else {
            return Ok(None);
        };
        self.queue.remove(&key);
        self.queued.remove(&next_id);
        let lease = Lease {
            service_start: at,
            arrival: key.1,
        };
        self.holders.insert(next_id, lease);
        self.total_wait_time = total_wait;
        Ok(Some(next_id))
    }

    /// Brings the integrals up to `at` and returns the metrics over `[0, at]` (Swift `metrics(at:)`, which also
    /// updates the integrals). `NonMonotonicTime` for a time before the last update.
    pub fn metrics(&mut self, at: VirtualTime) -> Result<QueuingMetrics, ResourceError> {
        self.check_time(at)?;
        self.update_integrals(at);
        Ok(QueuingMetrics {
            total_arrivals: self.total_requests,
            total_departures: self.total_serviced,
            total_wait_time: self.total_wait_time,
            total_service_time: self.total_service_time,
            queue_time_integral_micros: self.queue_integral_micros,
            server_time_integral_micros: self.server_integral_micros,
            duration: at,
        })
    }

    fn check_time(&self, at: VirtualTime) -> Result<(), ResourceError> {
        if at < self.last_update_time {
            return Err(ResourceError::NonMonotonicTime {
                target: at.ticks(),
                current: self.last_update_time.ticks(),
            });
        }
        Ok(())
    }

    /// Swift `updateIntegrals(at:)`, same operations in the same order: `integral += Double(count) * dt`.
    /// The caller has checked `at >= last_update_time`.
    fn update_integrals(&mut self, at: VirtualTime) {
        let dt = micros_f64(VirtualTime::from_ticks(
            at.ticks().saturating_sub(self.last_update_time.ticks()),
        ));
        self.queue_integral_micros += self.queue.len() as f64 * dt;
        self.server_integral_micros += self.holders.len() as f64 * dt;
        self.last_update_time = at;
    }
}
