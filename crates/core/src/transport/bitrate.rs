use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MIN_BITRATE_BPS: u32 = 1_000_000; // 1 Mbps floor
const MAX_BITRATE_BPS: u32 = 20_000_000; // 20 Mbps ceiling
const TARGET_LATENCY_MS: u64 = 55; // WiFi target P50
const WINDOW_SIZE: usize = 30; // frames to track

/// Adaptive bitrate estimator — measures decode latency and frame drops
/// to suggest optimal bitrate to the sender.
pub struct BitrateEstimator {
    latencies: VecDeque<Duration>,
    last_drop_check: Instant,
    frames_received: u64,
    frames_dropped: u64,
    current_bitrate: u32,
}

impl Default for BitrateEstimator {
    fn default() -> Self {
        Self::new()
    }
}

impl BitrateEstimator {
    pub fn new() -> Self {
        Self {
            latencies: VecDeque::with_capacity(WINDOW_SIZE),
            last_drop_check: Instant::now(),
            frames_received: 0,
            frames_dropped: 0,
            current_bitrate: 8_000_000, // start at 8 Mbps
        }
    }

    /// Record a frame's capture-to-decode latency.
    pub fn record_latency(&mut self, latency: Duration) {
        if self.latencies.len() >= WINDOW_SIZE {
            self.latencies.pop_front();
        }
        self.latencies.push_back(latency);
    }

    /// Record that a frame was dropped (not decoded in time).
    pub fn record_drop(&mut self) {
        self.frames_dropped += 1;
    }

    /// Record that a frame was received.
    pub fn record_received(&mut self) {
        self.frames_received += 1;
    }

    /// Compute the recommended bitrate based on current conditions.
    pub fn recommend_bitrate(&mut self) -> u32 {
        if self.latencies.is_empty() {
            return self.current_bitrate;
        }

        // Calculate P50 latency
        let mut sorted: Vec<Duration> = self.latencies.iter().copied().collect();
        sorted.sort();
        let p50 = sorted[sorted.len() / 2];

        // Calculate drop rate over the last window
        let drop_rate = if self.frames_received > 0 {
            self.frames_dropped as f64 / self.frames_received as f64
        } else {
            0.0
        };

        // Adjust bitrate based on latency and drop rate
        let mut new_bitrate = self.current_bitrate;

        if p50.as_millis() as u64 > TARGET_LATENCY_MS * 2 || drop_rate > 0.05 {
            // High latency or drops → reduce bitrate aggressively
            new_bitrate = (new_bitrate as f64 * 0.7) as u32;
        } else if p50.as_millis() as u64 > TARGET_LATENCY_MS {
            // Above target → reduce slightly
            new_bitrate = (new_bitrate as f64 * 0.9) as u32;
        } else if (p50.as_millis() as u64) < TARGET_LATENCY_MS / 2 && drop_rate < 0.01 {
            // Well below target and no drops → increase
            new_bitrate = (new_bitrate as f64 * 1.1) as u32;
        }

        self.current_bitrate = new_bitrate.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);

        // Reset drop counter periodically
        if self.last_drop_check.elapsed() > Duration::from_secs(5) {
            self.frames_dropped = 0;
            self.frames_received = 0;
            self.last_drop_check = Instant::now();
        }

        self.current_bitrate
    }

    /// Get the current bitrate estimate.
    pub fn current_bitrate(&self) -> u32 {
        self.current_bitrate
    }

    /// Get the current P50 latency.
    pub fn p50_latency(&self) -> Duration {
        if self.latencies.is_empty() {
            return Duration::ZERO;
        }
        let mut sorted: Vec<Duration> = self.latencies.iter().copied().collect();
        sorted.sort();
        sorted[sorted.len() / 2]
    }
}
