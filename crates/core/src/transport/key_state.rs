// Session key state management with rotation support.
//
// Maintains current + previous keys per direction for grace window.
// Re-derives keys from shared secret + epoch counter (no new ECDH).

use crate::crypto::aead::Nonce;
use crate::crypto::kdf::{derive_session_keys_epoch, EncryptionKey};
use crate::crypto::kex::SharedSecret;
use crate::error::CryptoError;
use crate::protocol::control::{ControlEvent, RekeyEvent};

/// Rekey trigger: rotate every 10 million frames (~46h at 60fps).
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
    fn derive_epoch_keys(
        &self,
        epoch: u32,
    ) -> Result<(EncryptionKey, EncryptionKey), CryptoError> {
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
        self.tx_keys.previous = Some(std::mem::replace(
            &mut self.tx_keys.current,
            new_d2s,
        ));
        self.rx_keys.previous = Some(std::mem::replace(
            &mut self.rx_keys.current,
            new_s2d,
        ));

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

    /// Build the nonce for TX at the current epoch.
    pub fn tx_nonce(&self, seq: u64, stream_id: u32) -> Nonce {
        if self.epoch == 0 {
            Nonce::from_seq_and_stream(seq, stream_id)
        } else {
            Nonce::from_epoch_seq_stream(self.epoch, seq, stream_id)
        }
    }
}
