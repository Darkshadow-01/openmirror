// Monotonic per-(epoch, stream) sequence guard: rejects replays and rollbacks.

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct ReplayGuard {
    last_seq: HashMap<(u32, u32), u64>,
}

impl ReplayGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&mut self, seq: u64, stream_id: u32, epoch: u32) -> bool {
        if seq == 0 {
            return false;
        }
        let key = (epoch, stream_id);
        match self.last_seq.get(&key) {
            Some(&last) if seq <= last => false,
            _ => {
                self.last_seq.insert(key, seq);
                true
            }
        }
    }

    pub fn last_seq(&self, stream_id: u32, epoch: u32) -> u64 {
        self.last_seq.get(&(epoch, stream_id)).copied().unwrap_or(0)
    }

    pub fn reset(&mut self) {
        self.last_seq.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_replay_rollback_and_fresh_zero() {
        let mut guard = ReplayGuard::new();
        assert!(!guard.check(0, 1, 0));
        assert_eq!(guard.last_seq(1, 0), 0);
        assert!(guard.check(1, 1, 0));
        assert!(!guard.check(1, 1, 0));
        assert!(!guard.check(0, 1, 0));
        assert!(guard.check(2, 1, 0));
        assert!(guard.check(1, 2, 0));
        guard.reset();
        assert!(!guard.check(0, 1, 0));
        assert!(guard.check(1, 1, 0));
    }
}
