// HKDF-SHA256 session key derivation.

use crate::crypto::kex::SharedSecret;
use crate::error::CryptoError;
use ring::hkdf::{Salt, HKDF_SHA256};
use zeroize::Zeroize;

pub const ENC_KEY_LEN: usize = 32;

#[derive(Clone)]
pub struct EncryptionKey(pub [u8; ENC_KEY_LEN]);

impl EncryptionKey {
    pub fn from_bytes(bytes: [u8; ENC_KEY_LEN]) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for EncryptionKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Derive session keys from the ECDH shared secret at epoch 0.
/// Backward-compatible: uses original info strings for epoch 0.
pub fn derive_session_keys(
    shared_secret: &SharedSecret,
) -> Result<(EncryptionKey, EncryptionKey), CryptoError> {
    derive_session_keys_epoch(shared_secret, 0)
}

/// Derive session keys for a given epoch.
/// Epoch 0 uses original info strings. Epoch N>0 uses epoch-tagged info strings.
pub fn derive_session_keys_epoch(
    shared_secret: &SharedSecret,
    epoch: u32,
) -> Result<(EncryptionKey, EncryptionKey), CryptoError> {
    let salt = Salt::new(HKDF_SHA256, b"openmirror-v1");
    let prk = salt.extract(shared_secret.as_bytes());

    let d2s_info = if epoch == 0 {
        b"openmirror-v1-d2s-enc".to_vec()
    } else {
        format!("openmirror-v1-d2s-enc-e{epoch}").into_bytes()
    };
    let s2d_info = if epoch == 0 {
        b"openmirror-v1-s2d-enc".to_vec()
    } else {
        format!("openmirror-v1-s2d-enc-e{epoch}").into_bytes()
    };

    let d2s_info_ref: &[&[u8]] = &[&d2s_info];
    let okm_d2s = prk
        .expand(d2s_info_ref, HKDF_SHA256)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;
    let mut d2s_key = [0u8; ENC_KEY_LEN];
    okm_d2s
        .fill(&mut d2s_key)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;

    let s2d_info_ref: &[&[u8]] = &[&s2d_info];
    let okm_s2d = prk
        .expand(s2d_info_ref, HKDF_SHA256)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;
    let mut s2d_key = [0u8; ENC_KEY_LEN];
    okm_s2d
        .fill(&mut s2d_key)
        .map_err(|_| CryptoError::KeyDerivationFailed)?;

    Ok((
        EncryptionKey::from_bytes(d2s_key),
        EncryptionKey::from_bytes(s2d_key),
    ))
}
