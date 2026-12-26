// Copyright (c) 2026 the Sarita project authors

//! Queueing metrics and the Little's-law validators (Swift `QueuingMetrics`).

use super::{micros_f64, secs_f64};
use crate::time::VirtualTime;
use serde::{Deserialize, Serialize};

/// Swift's default tolerance of the Little's-law validators: 5 % relative discrepancy.
pub const DEFAULT_LITTLES_LAW_TOLERANCE: f64 = 0.05;

/// Below this both sides of Little's law count as zero and the law holds (Swift's `1e-6`).
const NEGLIGIBLE: f64 = 1e-6;

/// The counts, cumulative times and integrals of a resource over `[0, duration]`, and the quantities derived from
/// them. Every formula is Swift's, with its units: rates per second, integrals in µs units, averages of times
/// truncated to whole microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QueuingMetrics {
    /// Requests observed.
    pub total_arrivals: u64,
    /// Releases observed.
    pub total_departures: u64,
    /// Queue waits of the requests granted from the queue.
    pub total_wait_time: VirtualTime,
    /// Service times of the released leases.
    pub total_service_time: VirtualTime,
    /// `∫₀ᵀ Q(t) dt` in µs units.
    #[serde(with = "crate::exact")]
    pub queue_time_integral_micros: f64,
    /// `∫₀ᵀ S(t) dt` in µs units.
    #[serde(with = "crate::exact")]
    pub server_time_integral_micros: f64,
    /// `T`, the end of the observation (measured from time zero).
    pub duration: VirtualTime,
}

impl QueuingMetrics {
    /// `λ = arrivals / T` per second; 0 for `T = 0`.
    #[must_use]
    pub fn arrival_rate(&self) -> f64 {
        per_second(self.total_arrivals, self.duration)
    }

    /// `γ = departures / T` per second; 0 for `T = 0`.
    #[must_use]
    pub fn departure_rate(&self) -> f64 {
        per_second(self.total_departures, self.duration)
    }

    /// `W̄q`: the total wait divided by the departures, truncated to whole µs; zero without departures.
    #[must_use]
    pub fn average_wait_time(&self) -> VirtualTime {
        average_micros(self.total_wait_time, self.total_departures)
    }

    /// `S̄`: the total service time divided by the departures, truncated to whole µs; zero without departures.
    #[must_use]
    pub fn average_service_time(&self) -> VirtualTime {
        average_micros(self.total_service_time, self.total_departures)
    }

    /// `W̄ = W̄q + S̄` (saturating; both are averages of times that fit).
    #[must_use]
    pub fn average_sojourn_time(&self) -> VirtualTime {
        self.average_wait_time()
            .saturating_add(self.average_service_time())
    }

    /// `L̄q = (1/T) ∫ Q dt`; 0 for `T = 0`.
    #[must_use]
    pub fn average_queue_length(&self) -> f64 {
        self.time_average(self.queue_time_integral_micros)
    }

    /// The time-average number of busy servers, `(1/T) ∫ S dt`; 0 for `T = 0`.
    #[must_use]
    pub fn average_server_occupancy(&self) -> f64 {
        self.time_average(self.server_time_integral_micros)
    }

    /// `L̄ = L̄q + S̄_active`, the time-average number in the system.
    #[must_use]
    pub fn average_system_length(&self) -> f64 {
        self.average_queue_length() + self.average_server_occupancy()
    }

    /// Little's law for the queue, `Lq = γ · W̄q`, within the relative `tolerance` (Swift's default is
    /// [`DEFAULT_LITTLES_LAW_TOLERANCE`]). Holds trivially when neither side exceeds 1e-6 (as in Swift, also when
    /// a side is NaN and the other negligible); otherwise a NaN side fails.
    #[must_use]
    pub fn validate_queue_littles_law(&self, tolerance: f64) -> bool {
        let expected = self.departure_rate() * secs_f64(self.average_wait_time());
        within(self.average_queue_length(), expected, tolerance)
    }

    /// Little's law for the whole system, `L = γ · W̄`, within the relative `tolerance`. As
    /// [`QueuingMetrics::validate_queue_littles_law`].
    #[must_use]
    pub fn validate_system_littles_law(&self, tolerance: f64) -> bool {
        let expected = self.departure_rate() * secs_f64(self.average_sojourn_time());
        within(self.average_system_length(), expected, tolerance)
    }

    fn time_average(&self, integral_micros: f64) -> f64 {
        if self.duration.ticks() == 0 {
            return 0.0;
        }
        integral_micros / micros_f64(self.duration)
    }
}

fn per_second(count: u64, duration: VirtualTime) -> f64 {
    let seconds = secs_f64(duration);
    if seconds > 0.0 {
        count as f64 / seconds
    } else {
        0.0
    }
}

fn average_micros(total: VirtualTime, count: u64) -> VirtualTime {
    if count == 0 {
        return VirtualTime::ZERO;
    }
    // `as_micros() / count` is at most `u64::MAX / 1000`, so it always fits in ns.
    VirtualTime::from_ticks((total.as_micros() / count).saturating_mul(1_000))
}

/// Swift's check: `|actual − expected| / max(actual, expected) <= tolerance`, true when both are negligible.
fn within(actual: f64, expected: f64, tolerance: f64) -> bool {
    if !(expected > NEGLIGIBLE || actual > NEGLIGIBLE) {
        return true;
    }
    let error = (actual - expected).abs() / actual.max(expected);
    error <= tolerance
}
