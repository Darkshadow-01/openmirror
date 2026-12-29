// Phase 3 (#70): Opus decode + 20 ms jitter buffer + closed-loop ABR math.
// Pure logic lives here so desktop playback (cpal) and loopback tests share
// the exact same pipeline decisions.

pub mod abr;
pub mod decoder;
pub mod jitter;

use std::collections::VecDeque;

pub use abr::AbrController;
pub use decoder::{
    AudioDecoder, AudioError, DecodedAudio, PCM_OUTPUT_CHANNELS, PCM_SAMPLES_PER_FRAME,
};
pub use jitter::{
    JitterBuffer, JitterPop, JitterPush, AUDIO_FRAME_DURATION_MS, DEFAULT_MAX_FRAMES,
    DEFAULT_TARGET_FRAMES,
};

/// Rolling decode-time window used for the ABR `decode_p50_us` field.
#[derive(Clone, Debug)]
pub struct DecodeStats {
    window: VecDeque<u32>,
    capacity: usize,
}

impl DecodeStats {
    pub fn new(capacity: usize) -> Self {
        Self {
            window: VecDeque::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
        }
    }

    pub fn record(&mut self, decode_us: u32) {
        if self.window.len() == self.capacity {
            self.window.pop_front();
        }
        self.window.push_back(decode_us);
    }

    pub fn p50_us(&self) -> u32 {
        if self.window.is_empty() {
            return 0;
        }
        let mut sorted: Vec<u32> = self.window.iter().copied().collect();
        sorted.sort_unstable();
        sorted[(sorted.len() - 1) / 2]
    }

    pub fn len(&self) -> usize {
        self.window.len()
    }

    pub fn is_empty(&self) -> bool {
        self.window.is_empty()
    }
}

impl Default for DecodeStats {
    fn default() -> Self {
        Self::new(50)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_stats_reports_lower_median_of_the_rolling_window() {
        let mut stats = DecodeStats::new(3);
        assert_eq!(stats.p50_us(), 0);
        stats.record(900);
        stats.record(100);
        stats.record(500);
        assert_eq!(stats.p50_us(), 500);
        stats.record(200);
        // Window is now [100, 500, 200] -> sorted [100, 200, 500].
        assert_eq!(stats.p50_us(), 200);
        assert_eq!(stats.len(), 3);
    }
}
