// Replay protection via monotonic sequence number checking per stream.
//
// Each stream (video=1, control=2, audio=3) maintains its own sequence counter.
// This allows USB↔WiFi handoff where sequence numbers reset per transport.

use std::collections::HashMap;

/// Per-stream replay guard tracking the last accepted sequence number.
///
/// Usage:
/// ```
/// use openmirror_core::protocol::replay_guard::ReplayGuard;
///
/// let mut guard = ReplayGuard::new();
/// assert!(guard.check(1, 1));  // stream 1, first frame
/// assert!(guard.check(2, 1));  // stream 1, next frame
/// assert!(!guard.check(1, 1)); // stream 1, replay rejected
/// assert!(guard.check(1, 2));  // stream 2, independent counter
/// ```
#[derive(Debug, Clone)]
pub struct ReplayGuard {
    last_seq: HashMap<u32, u64>,
}

impl ReplayGuard {
    /// Create a new replay guard with no previous state.
    pub fn new() -> Self {
        Self {
            last_seq: HashMap::new(),
        }
    }

    /// Check if a sequence number is valid (not a replay) for the given stream.
    /// Returns true if the frame should be accepted.
    pub fn check(&mut self, seq: u64, stream_id: u32) -> bool {
        match self.last_seq.get(&stream_id) {
            Some(&last) => {
                if seq <= last {
                    return false;
                }
                self.last_seq.insert(stream_id, seq);
                true
            }
            None => {
                self.last_seq.insert(stream_id, seq);
                true
            }
        }
    }

    /// Get the last accepted sequence number for a stream.
    pub fn last_seq(&self, stream_id: u32) -> u64 {
        self.last_seq.get(&stream_id).copied().unwrap_or(0)
    }

    /// Reset the guard for all streams (e.g., on reconnection).
    pub fn reset(&mut self) {
        self.last_seq.clear();
    }

    /// Reset the guard for a specific stream.
    pub fn reset_stream(&mut self, stream_id: u32) {
        self.last_seq.remove(&stream_id);
    }
}

impl Default for ReplayGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO_STREAM: u32 = 1;
    const CONTROL_STREAM: u32 = 2;

    #[test]
    fn test_first_frame_accepted() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
    }

    #[test]
    fn test_incrementing_seq_accepted() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
        assert!(guard.check(2, VIDEO_STREAM));
        assert!(guard.check(3, VIDEO_STREAM));
    }

    #[test]
    fn test_duplicate_seq_rejected() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
        assert!(!guard.check(1, VIDEO_STREAM));
    }

    #[test]
    fn test_out_of_order_rejected() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(2, VIDEO_STREAM));
        assert!(!guard.check(1, VIDEO_STREAM));
    }

    #[test]
    fn test_reset_allows_reuse() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
        guard.reset();
        assert!(guard.check(1, VIDEO_STREAM)); // accepted after reset
    }

    #[test]
    fn test_last_seq_tracked() {
        let mut guard = ReplayGuard::new();
        assert_eq!(guard.last_seq(VIDEO_STREAM), 0);
        guard.check(5, VIDEO_STREAM);
        assert_eq!(guard.last_seq(VIDEO_STREAM), 5);
        guard.check(10, VIDEO_STREAM);
        assert_eq!(guard.last_seq(VIDEO_STREAM), 10);
    }

    #[test]
    fn test_per_stream_independent() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
        assert!(guard.check(1, CONTROL_STREAM)); // independent counter
        assert!(!guard.check(1, VIDEO_STREAM)); // replay on video
        assert!(!guard.check(1, CONTROL_STREAM)); // replay on control
        assert!(guard.check(2, VIDEO_STREAM)); // video advances
        assert!(guard.check(2, CONTROL_STREAM)); // control advances
    }

    #[test]
    fn test_reset_stream_only() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM));
        assert!(guard.check(1, CONTROL_STREAM));
        guard.reset_stream(VIDEO_STREAM);
        assert!(guard.check(1, VIDEO_STREAM)); // video reset, accepted
        assert!(!guard.check(1, CONTROL_STREAM)); // control not reset, rejected
    }
}
