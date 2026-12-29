// Session key state management with rotation support.
//
// Maintains current + previous keys per direction for grace window.
// Re-derives keys from shared secret + epoch counter (no new ECDH).

use crate::crypto::aead::Nonce;
use crate::crypto::kdf::{derive_session_keys_epoch, EncryptionKey};
use crate::crypto::kex::SharedSecret;
use crate::error::CryptoError;
use crate::protocol::control::{ControlEvent, RekeyEvent};

/// Rekey trigger: rotate every 10 million **control** frames. Only
/// `record_tx_frame` callers count — video never calls it — so this is
/// input-event volume, not frame rate (the old "~46h at 60fps" read was
/// wrong: at a sustained 1 event/s it's ~116 days, i.e. the counter is a
/// safety valve, not a routine schedule). Do NOT wire video frames into
/// the counter: desktop video RX uses only `rx_keys.current` (no epoch
/// grace window), so a mid-session rekey would fail in-flight video AEAD
/// and tear the session down — appsec close-out review.
pub const REKEY_THRESHOLD: u64 = 10_000_000;

/// Grace window: accept old epoch for this many frames after rekey.
pub const GRACE_FRAMES: u64 = 64;

/// Per-direction key state: current + previous for grace window.
pub struct DirectionKeys {
    pub current: EncryptionKey,
    pub previous: Option<EncryptionKey>,
}

/// Manages session keys with rotation support.
/// Shared secret never changes — only epoch increments.
pub struct KeyState {
    shared_secret: SharedSecret,
    pub epoch: u32,
    pub tx_keys: DirectionKeys,
    pub rx_keys: DirectionKeys,
    pub rekeying: bool,
    tx_frame_count: u64,
}

impl KeyState {
    /// Create key state from pre-derived keys (for transports that derive during handshake).
    pub fn from_derived(
        shared_secret: SharedSecret,
        d2s: EncryptionKey,
        s2d: EncryptionKey,
    ) -> Result<Self, CryptoError> {
        Ok(Self {
            shared_secret,
            epoch: 0,
            tx_keys: DirectionKeys {
                current: d2s,
                previous: None,
            },
            rx_keys: DirectionKeys {
                current: s2d,
                previous: None,
            },
            rekeying: false,
            tx_frame_count: 0,
        })
    }

    /// Derive new keys for the given epoch from the shared secret.
    fn derive_epoch_keys(&self, epoch: u32) -> Result<(EncryptionKey, EncryptionKey), CryptoError> {
        derive_session_keys_epoch(&self.shared_secret, epoch)
    }

    /// Build a Rekey event for the next epoch. Does NOT install keys —
    /// caller must call `install_rekey` after sending the event.
    pub fn prepare_rekey(&mut self) -> Result<ControlEvent, CryptoError> {
        let new_epoch = self.epoch + 1;
        self.rekeying = true;
        Ok(ControlEvent::Rekey(RekeyEvent { new_epoch }))
    }

    /// Install new keys after Rekey event sent/received.
    /// Moves current keys to previous, installs derived keys as current.
    pub fn install_rekey(&mut self, new_epoch: u32) -> Result<(), CryptoError> {
        let (new_d2s, new_s2d) = self.derive_epoch_keys(new_epoch)?;

        // Shift current → previous, install new as current
        self.tx_keys.previous = Some(std::mem::replace(&mut self.tx_keys.current, new_d2s));
        self.rx_keys.previous = Some(std::mem::replace(&mut self.rx_keys.current, new_s2d));

        self.epoch = new_epoch;
        self.rekeying = false;
        self.tx_frame_count = 0;

        tracing::info!("[keystate] rotated to epoch {new_epoch}");
        Ok(())
    }

    /// Record a transmitted frame. Returns true if rekey threshold reached.
    pub fn record_tx_frame(&mut self) -> bool {
        self.tx_frame_count += 1;
        self.tx_frame_count >= REKEY_THRESHOLD && !self.rekeying
    }

    /// Test-only: jump the TX frame counter near the rekey threshold
    /// (sending 10M real frames is not a viable test).
    #[cfg(test)]
    pub(crate) fn force_tx_count(&mut self, n: u64) {
        self.tx_frame_count = n;
    }

    /// Build the nonce for TX at the current epoch.
    pub fn tx_nonce(&self, seq: u64, stream_id: u32) -> Nonce {
        if self.epoch == 0 {
            Nonce::from_seq_and_stream(seq, stream_id)
        } else {
            Nonce::from_epoch_seq_stream(self.epoch, seq, stream_id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> KeyState {
        KeyState::from_derived(
            crate::crypto::kex::SharedSecret([1u8; 32]),
            EncryptionKey::from_bytes([2u8; 32]),
            EncryptionKey::from_bytes([3u8; 32]),
        )
        .unwrap()
    }

    #[test]
    fn rekey_threshold_fires_exactly_once_per_epoch() {
        let mut ks = test_state();
        ks.force_tx_count(REKEY_THRESHOLD - 1);
        assert!(ks.record_tx_frame(), "crossing the threshold must fire");
        ks.rekeying = true; // what `send_control_frame` does with the bool (F4③)
        assert!(
            !ks.record_tx_frame(),
            "must not fire again before the rekey installs"
        );
        ks.install_rekey(1).unwrap();
        assert_eq!(ks.epoch, 1, "install must rotate the epoch");
        assert!(!ks.rekeying, "install must clear the pending flag");
        ks.force_tx_count(REKEY_THRESHOLD - 1);
        assert!(ks.record_tx_frame(), "the next epoch arms again");
    }

    #[test]
    fn below_threshold_never_arms_rekeying() {
        let mut ks = test_state();
        ks.force_tx_count(REKEY_THRESHOLD - 2);
        assert!(!ks.record_tx_frame());
        assert!(!ks.rekeying);
    }
}
