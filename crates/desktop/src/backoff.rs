//! Bounded exponential reconnect backoff with capped jitter.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_RECONNECT_INITIAL: Duration = Duration::from_millis(500);
pub const DEFAULT_RECONNECT_MAX: Duration = Duration::from_secs(30);
pub const JITTER_MAX_PERCENT: u32 = 20;

#[derive(Clone, Debug)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    attempt: u32,
}

impl Backoff {
    pub fn new(initial: Duration, max: Duration) -> Self {
        Self {
            initial,
            max: max.max(initial),
            attempt: 0,
        }
    }

    pub fn attempts(&self) -> u32 {
        self.attempt
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Next delay: min(initial * 2^attempt, max) plus 0..=20% jitter, capped at max.
    /// `jitter_percent` is clamped to 0..=20 so callers/tests can inject deterministic values.
    pub fn next_delay_with_jitter(&mut self, jitter_percent: u32) -> Duration {
        let shift = self.attempt.min(30);
        let multiplier = 1u64 << shift;
        let base_ms = (self.initial.as_millis() as u64)
            .saturating_mul(multiplier)
            .min(self.max.as_millis() as u64);
        let jitter_pct = jitter_percent.min(JITTER_MAX_PERCENT) as u64;
        let delay_ms = base_ms
            .saturating_add(base_ms.saturating_mul(jitter_pct) / 100)
            .min(self.max.as_millis() as u64);
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_millis(delay_ms)
    }

    pub fn next_delay(&mut self) -> Duration {
        self.next_delay_with_jitter(time_jitter_percent())
    }
}

/// Coarse non-cryptographic jitter source; enough to avoid identical retry bursts.
pub fn time_jitter_percent() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    ((nanos / 1_000_000) % u128::from(JITTER_MAX_PERCENT + 1)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_exponential_with_capped_jitter_and_reset() {
        let mut backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(4));
        assert_eq!(
            backoff.next_delay_with_jitter(0),
            Duration::from_millis(500)
        );
        assert_eq!(
            backoff.next_delay_with_jitter(0),
            Duration::from_millis(1000)
        );
        assert_eq!(
            backoff.next_delay_with_jitter(0),
            Duration::from_millis(2000)
        );
        assert_eq!(backoff.next_delay_with_jitter(0), Duration::from_secs(4));
        assert_eq!(backoff.next_delay_with_jitter(0), Duration::from_secs(4));

        let mut jittered = Backoff::new(Duration::from_secs(1), Duration::from_secs(2));
        assert_eq!(
            jittered.next_delay_with_jitter(20),
            Duration::from_millis(1200)
        );
        assert_eq!(jittered.next_delay_with_jitter(20), Duration::from_secs(2));
        assert_eq!(jittered.next_delay_with_jitter(99), Duration::from_secs(2));

        jittered.reset();
        assert_eq!(jittered.attempts(), 0);
        assert_eq!(jittered.next_delay_with_jitter(0), Duration::from_secs(1));
    }

    #[test]
    fn production_jitter_stays_within_bounds() {
        let mut backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(3));
        for _ in 0..8 {
            let delay = backoff.next_delay();
            assert!(delay >= Duration::from_secs(1));
            assert!(delay <= Duration::from_secs(3));
        }
    }
}
