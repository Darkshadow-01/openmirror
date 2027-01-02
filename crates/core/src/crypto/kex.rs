// ECDH shared secret computation using x25519-dalek.

use crate::crypto::keypair::{PrivateKey, PublicKey};
use crate::error::CryptoError;
use x25519_dalek::x25519;
use zeroize::Zeroize;

pub const SHARED_SECRET_LEN: usize = 32;

pub struct SharedSecret(pub [u8; SHARED_SECRET_LEN]);

impl SharedSecret {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Clone for SharedSecret {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl Drop for SharedSecret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Compute the X25519 ECDH shared secret from our private key and their public key.
pub fn compute_shared_secret(
    our_private: &PrivateKey,
    their_public: &PublicKey,
) -> Result<SharedSecret, CryptoError> {
    let shared = x25519(our_private.0, their_public.0);
    if shared.iter().all(|&byte| byte == 0) {
        return Err(CryptoError::KeyDerivationFailed);
    }
    Ok(SharedSecret(shared))
}
