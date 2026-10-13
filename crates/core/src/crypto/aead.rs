// ChaCha20-Poly1305 encrypt/decrypt with nonce from sequence number.

use crate::crypto::kdf::EncryptionKey;
use crate::error::CryptoError;
use ring::aead::{self, LessSafeKey};

/// Length of the nonce for ChaCha20-Poly1305 (12 bytes for IETF variant)
pub const NONCE_LEN: usize = 12;

/// Length of the authentication tag (16 bytes for ChaCha20-Poly1305)
pub const TAG_LEN: usize = 16;

/// A nonce constructed from sequence number and stream ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonce(pub [u8; NONCE_LEN]);

impl Nonce {
    pub fn from_seq_and_stream(seq: u64, stream_id: u32) -> Self {
        let mut nonce = [0u8; NONCE_LEN];
        nonce[0..8].copy_from_slice(&seq.to_be_bytes());
        nonce[8..12].copy_from_slice(&stream_id.to_be_bytes());
        Self(nonce)
    }

    /// Epoch-aware nonce: [4B epoch][4B stream_id][4B seq_lo32].
    /// Used after key rotation — different epoch = different key = unique nonce space.
    pub fn from_epoch_seq_stream(epoch: u32, seq: u64, stream_id: u32) -> Self {
        debug_assert!(
            seq <= u32::MAX as u64,
            "seq {seq} exceeds nonce space — trigger rekey first"
        );
        let mut nonce = [0u8; NONCE_LEN];
        nonce[0..4].copy_from_slice(&epoch.to_be_bytes());
        nonce[4..8].copy_from_slice(&stream_id.to_be_bytes());
        nonce[8..12].copy_from_slice(&(seq as u32).to_be_bytes());
        Self(nonce)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_ring_nonce(self) -> aead::Nonce {
        aead::Nonce::assume_unique_for_key(self.0)
    }
}

/// Frame ciphertext with authentication tag.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ciphertext {
    pub data: Vec<u8>,
    pub tag: [u8; TAG_LEN],
}

impl Ciphertext {
    pub fn new(data: Vec<u8>, tag: [u8; TAG_LEN]) -> Self {
        Self { data, tag }
    }
}

fn make_key(key: &EncryptionKey) -> Result<LessSafeKey, CryptoError> {
    let unbound = aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key.as_bytes())
        .map_err(|_| CryptoError::EncryptionFailed)?;
    Ok(LessSafeKey::new(unbound))
}

/// Encrypt plaintext using ChaCha20-Poly1305.
pub fn encrypt(
    key: &EncryptionKey,
    nonce: &Nonce,
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Ciphertext, CryptoError> {
    let less_safe = make_key(key)?;
    let ring_nonce = nonce.into_ring_nonce();

    let mut in_out = plaintext.to_vec();
    less_safe
        .seal_in_place_append_tag(ring_nonce, aead::Aad::from(aad), &mut in_out)
        .map_err(|_| CryptoError::EncryptionFailed)?;

    let data_len = in_out.len() - TAG_LEN;
    let tag_bytes: [u8; TAG_LEN] = in_out[data_len..]
        .try_into()
        .map_err(|_| CryptoError::EncryptionFailed)?;
    in_out.truncate(data_len);

    Ok(Ciphertext::new(in_out, tag_bytes))
}

/// Decrypt ciphertext using ChaCha20-Poly1305.
pub fn decrypt(
    key: &EncryptionKey,
    nonce: &Nonce,
    aad: &[u8],
    ciphertext: &Ciphertext,
) -> Result<Vec<u8>, CryptoError> {
    let less_safe = make_key(key)?;
    let ring_nonce = nonce.into_ring_nonce();

    let mut in_out = ciphertext.data.clone();
    in_out.extend_from_slice(&ciphertext.tag);

    let plaintext = less_safe
        .open_in_place(ring_nonce, aead::Aad::from(aad), &mut in_out)
        .map_err(|_| CryptoError::DecryptionFailed)?;

    Ok(plaintext.to_vec())
}
