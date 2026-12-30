// X25519 keypair generation using x25519-dalek.

use crate::error::CryptoError;
use x25519_dalek::{PublicKey as DalekPublicKey, StaticSecret};
use zeroize::Zeroize;

pub const PUBLIC_KEY_LEN: usize = 32;
pub const PRIVATE_KEY_LEN: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PublicKey(pub [u8; PUBLIC_KEY_LEN]);

impl PublicKey {
    pub fn from_slice(bytes: &[u8]) -> Result<Self, CryptoError> {
        if bytes.len() != PUBLIC_KEY_LEN {
            return Err(CryptoError::InvalidKeyLength);
        }
        let mut key = [0u8; PUBLIC_KEY_LEN];
        key.copy_from_slice(bytes);
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Base64url without padding, used in QR payloads and mDNS identity TXT.
    pub fn to_base64url(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.0)
    }

    pub fn from_base64url(text: &str) -> Result<Self, CryptoError> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(text)
            .map_err(|_| CryptoError::InvalidKeyLength)?;
        Self::from_slice(&bytes)
    }
}

#[derive(Clone)]
pub struct PrivateKey(pub [u8; PRIVATE_KEY_LEN]);

impl PrivateKey {
    pub fn from_slice(bytes: &[u8]) -> Result<Self, CryptoError> {
        if bytes.len() != PRIVATE_KEY_LEN {
            return Err(CryptoError::InvalidKeyLength);
        }
        let mut key = [0u8; PRIVATE_KEY_LEN];
        key.copy_from_slice(bytes);
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for PrivateKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A full X25519 keypair.
pub struct KeyPair {
    pub private: PrivateKey,
    pub public: PublicKey,
}

impl Clone for KeyPair {
    fn clone(&self) -> Self {
        Self {
            private: PrivateKey(self.private.0),
            public: self.public,
        }
    }
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyPair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

impl Drop for KeyPair {
    fn drop(&mut self) {
        self.private.0.zeroize();
    }
}

impl KeyPair {
    pub fn generate() -> Self {
        let secret = StaticSecret::random();
        let public = DalekPublicKey::from(&secret);
        KeyPair {
            private: PrivateKey(secret.to_bytes()),
            public: PublicKey(*public.as_bytes()),
        }
    }

    /// Reconstruct a KeyPair from a raw private key bytes.
    /// Derives the public key via X25519.
    pub fn from_private_bytes(bytes: [u8; PRIVATE_KEY_LEN]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = DalekPublicKey::from(&secret);
        KeyPair {
            private: PrivateKey(secret.to_bytes()),
            public: PublicKey(*public.as_bytes()),
        }
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }
    pub fn private(&self) -> &PrivateKey {
        &self.private
    }
}
