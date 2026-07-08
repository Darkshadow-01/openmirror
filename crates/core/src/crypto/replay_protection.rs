// Sequence number monotonicity check.

use crate::error::CryptoError;

#[derive(Debug, Clone, Copy, Default)]
pub struct ReplayProtection {
    max_seq: u64,
}

impl ReplayProtection {
    pub fn new() -> Self {
        Self { max_seq: 0 }
    }

    pub fn check_and_advance(&mut self, seq: u64) -> Result<(), CryptoError> {
        if seq <= self.max_seq {
            return Err(CryptoError::ReplayDetected(seq));
        }
        self.max_seq = seq;
        Ok(())
    }

    pub fn max_seq(&self) -> u64 {
        self.max_seq
    }

    pub fn reset(&mut self) {
        self.max_seq = 0;
    }
}
