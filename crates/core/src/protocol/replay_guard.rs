// Replay protection via monotonic sequence number checking per (epoch, stream).
//
// Each stream (video=1, control=2, audio=3) maintains its own sequence counter
// per key epoch. This prevents cross-epoch replay and supports key rotation.

use std::collections::HashMap;

/// Per-(epoch, stream) replay guard tracking the last accepted sequence number.
#[derive(Debug, Clone)]
pub struct ReplayGuard {
    last_seq: HashMap<(u32, u32), u64>,
}

impl ReplayGuard {
    /// Create a new replay guard with no previous state.
    pub fn new() -> Self {
        Self {
            last_seq: HashMap::new(),
        }
    }

    /// Check if a sequence number is valid (not a replay) for the given epoch and stream.
    /// Returns true if the frame should be accepted.
    pub fn check(&mut self, seq: u64, stream_id: u32, epoch: u32) -> bool {
        let key = (epoch, stream_id);
        match self.last_seq.get(&key) {
            Some(&last) => {
                if seq <= last {
                    return false;
                }
                self.last_seq.insert(key, seq);
                true
            }
            None => {
                self.last_seq.insert(key, seq);
                true
            }
        }
    }

    /// Get the last accepted sequence number for an (epoch, stream) pair.
    pub fn last_seq(&self, stream_id: u32, epoch: u32) -> u64 {
        self.last_seq
            .get(&(epoch, stream_id))
            .copied()
            .unwrap_or(0)
    }

    /// Reset the guard for all epochs and streams (e.g., on reconnection).
    pub fn reset(&mut self) {
        self.last_seq.clear();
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
        assert!(guard.check(1, VIDEO_STREAM, 0));
    }

    #[test]
    fn test_incrementing_seq_accepted() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM, 0));
        assert!(guard.check(2, VIDEO_STREAM, 0));
        assert!(guard.check(3, VIDEO_STREAM, 0));
    }

    #[test]
    fn test_duplicate_seq_rejected() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM, 0));
        assert!(!guard.check(1, VIDEO_STREAM, 0));
    }

    #[test]
    fn test_out_of_order_rejected() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(2, VIDEO_STREAM, 0));
        assert!(!guard.check(1, VIDEO_STREAM, 0));
    }

    #[test]
    fn test_reset_allows_reuse() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM, 0));
        guard.reset();
        assert!(guard.check(1, VIDEO_STREAM, 0));
    }

    #[test]
    fn test_per_epoch_independent() {
        let mut guard = ReplayGuard::new();
        assert!(guard.check(1, VIDEO_STREAM, 0));
        assert!(guard.check(1, VIDEO_STREAM, 1)); // different epoch, accepted
        assert!(!guard.check(1, VIDEO_STREAM, 0)); // same epoch, replay
        assert!(!guard.check(1, VIDEO_STREAM, 1)); // same epoch, replay
    }
}
