use std::sync::atomic::{AtomicU64, Ordering};

use crate::crypto::aead::{decrypt, encrypt, Nonce};
use crate::crypto::kdf::EncryptionKey;
use crate::error::CryptoError;
use crate::protocol::frame::{Frame, FramePayload};
use crate::protocol::frame_codec::{decode_frame, encode_frame};

const CONTROL_STREAM_ID: u32 = 1;

pub struct EncryptedCodec {
    tx_key: EncryptionKey,
    rx_key: EncryptionKey,
    seq: AtomicU64,
}

impl EncryptedCodec {
    pub fn new(tx_key: EncryptionKey, rx_key: EncryptionKey) -> Self {
        Self { tx_key, rx_key, seq: AtomicU64::new(1) }
    }

    pub fn encrypt_control(&self, payload: &FramePayload) -> Result<Vec<u8>, CryptoError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let plaintext = bincode::serialize(payload)
            .map_err(|e| CryptoError::Serialization(e.to_string()))?;
        let nonce = Nonce::from_seq_and_stream(seq, CONTROL_STREAM_ID);
        let cipher = encrypt(&self.tx_key, &nonce, b"openmirror-control", &plaintext)?;

        let frame = Frame {
            frame_type: crate::protocol::frame::FrameType::ControlEvent,
            seq,
            timestamp_us: 0,
            stream_id: CONTROL_STREAM_ID,
            payload: FramePayload::Video(crate::protocol::frame::VideoFrame {
                seq,
                timestamp_us: 0,
                codec: crate::protocol::frame::Codec::H264,
                is_keyframe: false,
                width: 0,
                height: 0,
                data: cipher,
            }),
        };
        encode_frame(&frame).map_err(|e| CryptoError::Serialization(e.to_string()))
    }

    pub fn decrypt_frame(&self, wire: &[u8]) -> Result<FramePayload, CryptoError> {
        let frame = decode_frame(wire)
            .map_err(|e| CryptoError::Serialization(e.to_string()))?;

        let cipher = match &frame.payload {
            FramePayload::Video(vf) => &vf.data,
            FramePayload::Control(_) => return Err(CryptoError::DecryptionFailed),
            FramePayload::Handshake(_) => return Err(CryptoError::DecryptionFailed),
            FramePayload::Heartbeat(_) => return Err(CryptoError::DecryptionFailed),
            FramePayload::Error(_) => return Err(CryptoError::DecryptionFailed),
            FramePayload::Audio(_) => return Err(CryptoError::DecryptionFailed),
        };

        let nonce = Nonce::from_seq_and_stream(frame.seq, frame.stream_id);
        let plaintext = decrypt(&self.rx_key, &nonce, b"openmirror-control", cipher)?;

        bincode::deserialize(&plaintext)
            .map_err(|e| CryptoError::Serialization(e.to_string()))
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::kdf::EncryptionKey;

    fn test_keys() -> (EncryptionKey, EncryptionKey) {
        let k1 = EncryptionKey::from_bytes([0xAB; 32]);
        let k2 = EncryptionKey::from_bytes([0xCD; 32]);
        (k1, k2)
    }

    #[test]
    fn test_encrypt_decrypt_round_trip() {
        let (tx, rx) = test_keys();
        let alice = EncryptedCodec::new(tx.clone(), rx.clone());
        let bob = EncryptedCodec::new(rx, tx);

        let payload = FramePayload::Control(
            crate::protocol::control::ControlEvent::Touch(
                crate::protocol::control::TouchEvent {
                    pointer_id: 0,
                    action: crate::protocol::control::TouchAction::Down,
                    x: 100.0,
                    y: 200.0,
                    pressure: 1.0,
                    timestamp_us: 1234,
                },
            ),
        );

        let wire = alice.encrypt_control(&payload).unwrap();
        let decrypted = bob.decrypt_frame(&wire).unwrap();

        assert_eq!(payload, decrypted);
    }

    #[test]
    fn test_wrong_key_fails() {
        let (tx, _rx) = test_keys();
        let wrong_rx = EncryptionKey::from_bytes([0xEF; 32]);
        let alice = EncryptedCodec::new(tx.clone(), tx.clone());
        let eve = EncryptedCodec::new(tx, wrong_rx);

        let payload = FramePayload::Heartbeat(
            crate::protocol::frame::Heartbeat {
                seq: 1, timestamp_us: 0, remb_bps: None,
                fraction_lost: 0, cumulative_lost: 0, highest_seq: 0,
            },
        );

        let wire = alice.encrypt_control(&payload).unwrap();
        assert!(eve.decrypt_frame(&wire).is_err());
    }
}