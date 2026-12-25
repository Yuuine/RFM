//! Sliding-window transfer speed sampling (~0.5 s refresh, computed over ~1 s).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Window over which throughput is measured.
const WINDOW: Duration = Duration::from_millis(1000);
/// Samples are retained at most this long even if updates pause (idle → 0).
const STALE: Duration = Duration::from_millis(1200);

#[derive(Debug, Default)]
pub struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
    bps: f64,
    last_cumulative: u64,
    last_time: Option<Instant>,
}

impl SpeedMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a cumulative transferred byte count and returns the current
    /// bytes-per-second estimate. Calling after an idle gap resets the window.
    pub fn update(&mut self, now: Instant, cumulative: u64) -> f64 {
        if let Some(last_time) = self.last_time
            && now.saturating_duration_since(last_time) > STALE
        {
            self.samples.clear();
        }
        if let Some(last_time) = self.last_time
            && now <= last_time
            && cumulative == self.last_cumulative
        {
            // Duplicate timestamp without progress: keep the previous estimate.
            return self.bps;
        }
        self.last_time = Some(now);
        self.last_cumulative = cumulative;
        self.samples.push_back((now, cumulative));
        self.prune(now);
        self.recompute(now)
    }

    /// Marks the transfer idle (speed becomes 0).
    pub fn reset(&mut self) {
        self.samples.clear();
        self.bps = 0.0;
        self.last_time = None;
        self.last_cumulative = 0;
    }

    pub fn bps(&self) -> f64 {
        self.bps
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&(t, _)) = self.samples.front() {
            if now.saturating_duration_since(t) > WINDOW && self.samples.len() > 2 {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        while self.samples.len() > 64 {
            self.samples.pop_front();
        }
    }

    fn recompute(&mut self, now: Instant) -> f64 {
        let Some(&(oldest_t, oldest_bytes)) = self.samples.front() else {
            self.bps = 0.0;
            return 0.0;
        };
        let elapsed = now.saturating_duration_since(oldest_t).as_secs_f64();
        if elapsed <= 0.0 || self.samples.len() < 2 {
            // A single burst sample: estimate using the full window proxy only
            // when progress is still happening; otherwise report 0.
            self.bps = 0.0;
            return 0.0;
        }
        let delta = self.last_cumulative.saturating_sub(oldest_bytes) as f64;
        self.bps = (delta / elapsed).max(0.0);
        self.bps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_zero_without_a_time_span_and_accrues_over_time() {
        let start = Instant::now();
        let mut meter = SpeedMeter::new();
        assert_eq!(meter.update(start, 0), 0.0);
        assert_eq!(meter.update(start, 100), 0.0);
        let bps = meter.update(start + Duration::from_millis(1000), 100_000);
        assert!((bps - 100_000.0).abs() < 1.0, "bps={bps}");
    }

    #[test]
    fn stale_gap_resets_estimate() {
        let start = Instant::now();
        let mut meter = SpeedMeter::new();
        meter.update(start, 0);
        meter.update(start + Duration::from_millis(500), 50_000);
        let bps = meter.update(start + Duration::from_millis(5000), 50_000);
        assert_eq!(bps, 0.0);
    }
}
