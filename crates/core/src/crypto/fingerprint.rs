// SHA256 pubkey fingerprint -> BIP39 6-word display string.

use crate::crypto::keypair::PublicKey;
use crate::error::CryptoError;
use ring::digest;

/// Length of the fingerprint in bytes (SHA-256 = 32 bytes)
pub const FINGERPRINT_LEN: usize = 32;

/// A fingerprint of a public key (SHA-256 hash).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fingerprint(pub [u8; FINGERPRINT_LEN]);

impl Fingerprint {
    /// Create a Fingerprint from a 32-byte array.
    pub fn from_bytes(bytes: [u8; FINGERPRINT_LEN]) -> Self {
        Self(bytes)
    }

    /// Create a Fingerprint from a byte slice.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, CryptoError> {
        if bytes.len() != FINGERPRINT_LEN {
            return Err(CryptoError::InvalidKeyLength);
        }
        let mut fp = [0u8; FINGERPRINT_LEN];
        fp.copy_from_slice(bytes);
        Ok(Self(fp))
    }

    /// Get the raw bytes of the fingerprint.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Convert to a hex string.
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Parse from a hex string.
    pub fn from_hex(s: &str) -> Result<Self, CryptoError> {
        let bytes = hex::decode(s).map_err(|_| CryptoError::InvalidKeyLength)?;
        Self::from_slice(&bytes)
    }
}

/// Compute the fingerprint of a public key (SHA-256).
pub fn compute_fingerprint(public_key: &PublicKey) -> Fingerprint {
    let digest = digest::digest(&digest::SHA256, public_key.as_bytes());
    let mut fp = [0u8; FINGERPRINT_LEN];
    fp.copy_from_slice(digest.as_ref());
    Fingerprint(fp)
}

/// Compute the combined fingerprint of two public keys (for SAS verification).
/// Order-independent: keys are sorted lexicographically before hashing
/// so both sides produce the same fingerprint.
pub fn compute_combined_fingerprint(
    public_key_a: &PublicKey,
    public_key_b: &PublicKey,
) -> Fingerprint {
    let (first, second) = if public_key_a.as_bytes() <= public_key_b.as_bytes() {
        (public_key_a.as_bytes(), public_key_b.as_bytes())
    } else {
        (public_key_b.as_bytes(), public_key_a.as_bytes())
    };
    let mut combined = Vec::with_capacity(64);
    combined.extend_from_slice(first);
    combined.extend_from_slice(second);
    let digest = digest::digest(&digest::SHA256, &combined);
    let mut fp = [0u8; FINGERPRINT_LEN];
    fp.copy_from_slice(digest.as_ref());
    Fingerprint(fp)
}

// ponytail: hex display instead of BIP39 — 12 hex chars = 48 bits of SAS
// upgrade to BIP39 if users struggle to compare hex

/// Convert a fingerprint to a human-readable SAS string (first 12 hex characters).
pub fn fingerprint_to_sas_string(fingerprint: &Fingerprint) -> String {
    hex::encode(&fingerprint.as_bytes()[..6])
}
