// QR-code LAN pairing (PRD F3.8): the desktop displays a URI encoding its
// X25519 identity, the target LAN endpoint, a single-use 128-bit secret and
// an absolute expiry. The device proves possession of the secret with an
// HMAC-SHA256 over its own identity key and the desktop identity key.
//
// PairingMode is the single-use/TTL/failed-attempt gate used by both sides:
// the desktop verifies the proof, the device issues it. The existing SAS/TOFU
// flow in `pairing.rs` is untouched and remains the fallback.

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use rand::RngCore;
use ring::hmac;

use crate::crypto::keypair::PublicKey;
use crate::error::PairingError;

pub const QR_PAIRING_URI_PREFIX: &str = "openmirror://pair?";
pub const QR_PAIRING_URI_VERSION: u8 = 1;
pub const QR_PAIRING_SECRET_BYTES: usize = 16;
pub const QR_PAIRING_PROOF_VERSION: u8 = 1;
pub const QR_PAIRING_PROOF_BYTES: usize = 1 + 32;
pub const QR_PAIRING_ACK_BYTES: usize = 1;
pub const QR_PAIRING_PROOF_DOMAIN: &[u8] = b"openmirror-qr-pair-v1";
pub const QR_PAIRING_DEFAULT_TTL_MS: u64 = 120_000;
pub const QR_PAIRING_MAX_TTL_MS: u64 = 600_000;
pub const QR_PAIRING_MAX_FAILED_ATTEMPTS: u32 = 5;

fn b64() -> &'static base64::engine::general_purpose::GeneralPurpose {
    &base64::engine::general_purpose::URL_SAFE_NO_PAD
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !host.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '/' | '\\' | '?' | '#' | '&' | '=' | '%')
        })
}

/// One pairing offer. Debug redacts the secret so it cannot leak via logs.
#[derive(Clone)]
pub struct QrPairingOffer {
    desktop_public: PublicKey,
    host: String,
    port: u16,
    secret: [u8; QR_PAIRING_SECRET_BYTES],
    expires_at_ms: u64,
}

impl std::fmt::Debug for QrPairingOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrPairingOffer")
            .field("desktop_public", &self.desktop_public)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("secret", &"<redacted>")
            .field("expires_at_ms", &self.expires_at_ms)
            .finish()
    }
}

impl QrPairingOffer {
    pub fn new(
        desktop_public: PublicKey,
        host: impl Into<String>,
        port: u16,
        secret: [u8; QR_PAIRING_SECRET_BYTES],
        expires_at_ms: u64,
    ) -> Result<Self, PairingError> {
        let host = host.into();
        if !is_valid_host(&host) {
            return Err(PairingError::InvalidUri("invalid endpoint host".into()));
        }
        if port == 0 {
            return Err(PairingError::InvalidUri("port must be non-zero".into()));
        }
        if expires_at_ms == 0 {
            return Err(PairingError::InvalidUri("expiry must be non-zero".into()));
        }
        Ok(Self {
            desktop_public,
            host,
            port,
            secret,
            expires_at_ms,
        })
    }

    pub fn generate(
        desktop_public: PublicKey,
        host: impl Into<String>,
        port: u16,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<Self, PairingError> {
        if ttl_ms == 0 || ttl_ms > QR_PAIRING_MAX_TTL_MS {
            return Err(PairingError::InvalidTtl);
        }
        let mut secret = [0u8; QR_PAIRING_SECRET_BYTES];
        rand::rngs::OsRng.fill_bytes(&mut secret);
        let expires_at_ms = now_ms.checked_add(ttl_ms).ok_or(PairingError::InvalidTtl)?;
        Self::new(desktop_public, host, port, secret, expires_at_ms)
    }

    pub fn desktop_public(&self) -> PublicKey {
        self.desktop_public
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn secret(&self) -> &[u8; QR_PAIRING_SECRET_BYTES] {
        &self.secret
    }

    pub fn expires_at_ms(&self) -> u64 {
        self.expires_at_ms
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_at_ms
    }

    /// HMAC-SHA256(secret, domain || desktop_pub || device_pub || exp_le).
    pub fn proof_for(&self, device_public: &PublicKey) -> QrPairingProof {
        QrPairingProof {
            version: QR_PAIRING_PROOF_VERSION,
            mac: pairing_hmac(
                &self.secret,
                &self.desktop_public,
                device_public,
                self.expires_at_ms,
            ),
        }
    }

    /// Canonical URI: `openmirror://pair?v=1&host=..&port=..&pk=..&secret=..&exp=..`.
    pub fn encode_uri(&self) -> String {
        format!(
            "{QR_PAIRING_URI_PREFIX}v={QR_PAIRING_URI_VERSION}&host={}&port={}&pk={}&secret={}&exp={}",
            self.host,
            self.port,
            b64().encode(self.desktop_public.as_bytes()),
            b64().encode(self.secret),
            self.expires_at_ms,
        )
    }

    pub fn parse_uri(uri: &str) -> Result<Self, PairingError> {
        let body = uri
            .strip_prefix(QR_PAIRING_URI_PREFIX)
            .ok_or_else(|| PairingError::InvalidUri("wrong scheme or prefix".into()))?;
        let mut version = None;
        let mut host = None;
        let mut port = None;
        let mut pk = None;
        let mut secret = None;
        let mut exp = None;
        let mut count = 0usize;
        for part in body.split('&') {
            count += 1;
            let (key, value) = part
                .split_once('=')
                .ok_or_else(|| PairingError::InvalidUri("malformed query parameter".into()))?;
            let slot_taken = match key {
                "v" => {
                    let duplicate = version.replace(value);
                    duplicate.is_some()
                }
                "host" => {
                    let duplicate = host.replace(value);
                    duplicate.is_some()
                }
                "port" => {
                    let duplicate = port.replace(value);
                    duplicate.is_some()
                }
                "pk" => {
                    let duplicate = pk.replace(value);
                    duplicate.is_some()
                }
                "secret" => {
                    let duplicate = secret.replace(value);
                    duplicate.is_some()
                }
                "exp" => {
                    let duplicate = exp.replace(value);
                    duplicate.is_some()
                }
                _ => return Err(PairingError::InvalidUri("unknown query parameter".into())),
            };
            if slot_taken {
                return Err(PairingError::InvalidUri("duplicate query parameter".into()));
            }
        }
        if count != 6 {
            return Err(PairingError::InvalidUri("wrong parameter count".into()));
        }
        let parsed_version: u8 = version
            .ok_or_else(|| PairingError::InvalidUri("missing v".into()))?
            .parse()
            .map_err(|_| PairingError::InvalidUri("invalid v".into()))?;
        if parsed_version != QR_PAIRING_URI_VERSION {
            return Err(PairingError::InvalidUri("unsupported version".into()));
        }
        let host = host
            .ok_or_else(|| PairingError::InvalidUri("missing host".into()))?
            .to_string();
        let port: u16 = port
            .ok_or_else(|| PairingError::InvalidUri("missing port".into()))?
            .parse()
            .map_err(|_| PairingError::InvalidUri("invalid port".into()))?;
        let pk_bytes = b64()
            .decode(pk.ok_or_else(|| PairingError::InvalidUri("missing pk".into()))?)
            .map_err(|_| PairingError::InvalidUri("invalid pk encoding".into()))?;
        let desktop_public = PublicKey::from_slice(&pk_bytes)
            .map_err(|_| PairingError::InvalidUri("invalid pk length".into()))?;
        let secret_bytes = b64()
            .decode(secret.ok_or_else(|| PairingError::InvalidUri("missing secret".into()))?)
            .map_err(|_| PairingError::InvalidUri("invalid secret encoding".into()))?;
        if secret_bytes.len() != QR_PAIRING_SECRET_BYTES {
            return Err(PairingError::InvalidUri("invalid secret length".into()));
        }
        let mut secret = [0u8; QR_PAIRING_SECRET_BYTES];
        secret.copy_from_slice(&secret_bytes);
        let expires_at_ms = exp
            .ok_or_else(|| PairingError::InvalidUri("missing exp".into()))?
            .parse()
            .map_err(|_| PairingError::InvalidUri("invalid exp".into()))?;
        Self::new(desktop_public, host, port, secret, expires_at_ms)
    }
}

/// Stream-0 proof frame payload: `[1B version=1][32B HMAC-SHA256]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QrPairingProof {
    pub version: u8,
    pub mac: [u8; 32],
}

impl QrPairingProof {
    pub fn encode(&self) -> [u8; QR_PAIRING_PROOF_BYTES] {
        let mut out = [0u8; QR_PAIRING_PROOF_BYTES];
        out[0] = self.version;
        out[1..].copy_from_slice(&self.mac);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, PairingError> {
        if bytes.len() != QR_PAIRING_PROOF_BYTES {
            return Err(PairingError::InvalidProof("wrong proof length".into()));
        }
        if bytes[0] != QR_PAIRING_PROOF_VERSION {
            return Err(PairingError::InvalidProof(
                "unsupported proof version".into(),
            ));
        }
        let mut mac = [0u8; 32];
        mac.copy_from_slice(&bytes[1..]);
        Ok(Self {
            version: bytes[0],
            mac,
        })
    }
}

/// Pairing ack frame payload: `[1B version=1]`.
pub fn pairing_ack_payload() -> [u8; QR_PAIRING_ACK_BYTES] {
    [QR_PAIRING_PROOF_VERSION]
}

pub fn pairing_ack_valid(payload: &[u8]) -> bool {
    payload == pairing_ack_payload()
}

fn pairing_hmac_message(
    desktop_public: &PublicKey,
    device_public: &PublicKey,
    expires_at_ms: u64,
) -> Vec<u8> {
    let mut message = Vec::with_capacity(QR_PAIRING_PROOF_DOMAIN.len() + 32 + 32 + 8);
    message.extend_from_slice(QR_PAIRING_PROOF_DOMAIN);
    message.extend_from_slice(desktop_public.as_bytes());
    message.extend_from_slice(device_public.as_bytes());
    message.extend_from_slice(&expires_at_ms.to_le_bytes());
    message
}

pub fn pairing_hmac(
    secret: &[u8; QR_PAIRING_SECRET_BYTES],
    desktop_public: &PublicKey,
    device_public: &PublicKey,
    expires_at_ms: u64,
) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let message = pairing_hmac_message(desktop_public, device_public, expires_at_ms);
    let tag = hmac::sign(&key, &message);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// Active pairing-mode gate with single-use, TTL, and failed-attempt limits.
/// The desktop calls `verify_proof`; the device calls `issue_proof` then
/// `complete_issuer` after the desktop's ack.
pub struct QrPairingMode {
    offer: QrPairingOffer,
    max_failed_attempts: u32,
    failed_attempts: u32,
    active: bool,
}

impl QrPairingMode {
    pub fn new(offer: QrPairingOffer, max_failed_attempts: u32) -> Result<Self, PairingError> {
        if max_failed_attempts == 0 {
            return Err(PairingError::InvalidTtl);
        }
        Ok(Self {
            offer,
            max_failed_attempts,
            failed_attempts: 0,
            active: true,
        })
    }

    pub fn with_default_attempts(offer: QrPairingOffer) -> Result<Self, PairingError> {
        Self::new(offer, QR_PAIRING_MAX_FAILED_ATTEMPTS)
    }

    pub fn offer(&self) -> &QrPairingOffer {
        &self.offer
    }

    pub fn failed_attempts(&self) -> u32 {
        self.failed_attempts
    }

    /// True while active, unexpired and under the failed-attempt limit.
    pub fn is_active(&self, now_ms: u64) -> bool {
        self.active
            && self.failed_attempts < self.max_failed_attempts
            && !self.offer.is_expired(now_ms)
    }

    /// Exit pairing mode on expiry; returns whether mode remains active.
    pub fn poll(&mut self, now_ms: u64) -> bool {
        if self.active && self.offer.is_expired(now_ms) {
            self.active = false;
        }
        self.active
            && self.failed_attempts < self.max_failed_attempts
            && !self.offer.is_expired(now_ms)
    }

    pub fn cancel(&mut self) {
        self.active = false;
    }

    fn fail(&mut self) -> PairingError {
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= self.max_failed_attempts {
            self.active = false;
            PairingError::TooManyAttempts
        } else {
            PairingError::ProofMismatch
        }
    }

    /// Desktop side: verify a device's proof against the active offer.
    pub fn verify_proof(
        &mut self,
        now_ms: u64,
        device_public: &PublicKey,
        proof: &QrPairingProof,
    ) -> Result<(), PairingError> {
        if !self.active || self.failed_attempts >= self.max_failed_attempts {
            return Err(PairingError::Inactive);
        }
        if self.offer.is_expired(now_ms) {
            self.active = false;
            return Err(PairingError::Expired);
        }
        if proof.version != QR_PAIRING_PROOF_VERSION {
            return Err(self.fail());
        }
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.offer.secret);
        let message = pairing_hmac_message(
            &self.offer.desktop_public,
            device_public,
            self.offer.expires_at_ms,
        );
        if hmac::verify(&key, &message, &proof.mac).is_err() {
            return Err(self.fail());
        }
        self.active = false; // single-use
        Ok(())
    }

    /// Device side: verify the desktop identity from the QR and issue the
    /// proof. Mode stays active until `complete_issuer` (after the ack) so a
    /// dropped connection does not consume the code before pairing succeeds.
    pub fn issue_proof(
        &mut self,
        now_ms: u64,
        desktop_public: &PublicKey,
        device_public: &PublicKey,
    ) -> Result<QrPairingProof, PairingError> {
        if !self.active || self.failed_attempts >= self.max_failed_attempts {
            return Err(PairingError::Inactive);
        }
        if self.offer.is_expired(now_ms) {
            self.active = false;
            return Err(PairingError::Expired);
        }
        if desktop_public != &self.offer.desktop_public {
            self.failed_attempts = self.failed_attempts.saturating_add(1);
            if self.failed_attempts >= self.max_failed_attempts {
                self.active = false;
                return Err(PairingError::TooManyAttempts);
            }
            return Err(PairingError::IdentityMismatch);
        }
        Ok(self.offer.proof_for(device_public))
    }

    /// Device side: desktop acknowledged the proof; exit pairing mode.
    pub fn complete_issuer(&mut self) {
        self.active = false;
    }

    /// Device side: count a rejected acknowledgement / failed attempt.
    pub fn record_failed_attempt(&mut self) -> Result<(), PairingError> {
        if !self.active {
            return Err(PairingError::Inactive);
        }
        Err(self.fail())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::keypair::KeyPair;

    #[test]
    fn hmac_binds_both_identities_and_expiry() {
        let desktop = KeyPair::generate();
        let device = KeyPair::generate();
        let other = KeyPair::generate();
        let secret = [7u8; 16];
        let base = pairing_hmac(&secret, &desktop.public(), &device.public(), 1000);
        assert_ne!(
            base,
            pairing_hmac(&secret, &desktop.public(), &other.public(), 1000)
        );
        assert_ne!(
            base,
            pairing_hmac(&secret, &other.public(), &device.public(), 1000)
        );
        assert_ne!(
            base,
            pairing_hmac(&secret, &desktop.public(), &device.public(), 1001)
        );
    }
}
