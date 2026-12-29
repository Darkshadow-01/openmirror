// SHA256 pubkey fingerprint -> 6-word SAS display string.

use crate::crypto::keypair::PublicKey;
use ring::digest;

/// Length of the fingerprint in bytes (SHA-256 = 32 bytes)
pub const FINGERPRINT_LEN: usize = 32;

/// A fingerprint of a public key (SHA-256 hash).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fingerprint(pub [u8; FINGERPRINT_LEN]);

impl Fingerprint {
    /// Get the raw bytes of the fingerprint.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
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

/// Convert a fingerprint to a human-readable 6-word SAS string.
pub use crate::crypto::sas::fingerprint_to_sas_string;

/// Convert a fingerprint to a 6-digit numeric SAS for compact UI display.
pub use crate::crypto::sas::fingerprint_to_sas_digits;
