// TOFU pairing for LAN peers (PHASE_2 §1): the 6-word SAS is derived from the
// combined X25519 public keys exactly like the USB handshake. First trust pins
// the peer key in the OS keychain; later connections verify silently. A key
// change against an existing pin fails closed (no silent re-pair).
//
// SQLite stores discovery metadata only. Private keys never leave the keychain
// (`crypto::keystore`); peer public keys pinned here also live in the keychain.

use base64::Engine;
use keyring::Entry;

use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::keypair::PublicKey;
use crate::discovery::{is_discovery_fingerprint, LanEndpoint};
use crate::error::DiscoveryError;

const SERVICE: &str = "openmirror";
const PEER_PREFIX: &str = "lan-peer-";

/// Result of the user's SAS decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingStatus {
    /// First pairing accepted; the peer key is now pinned.
    Trusted,
    /// Peer was already pinned with the same key; SAS prompt was not needed.
    AlreadyTrusted,
    /// User rejected the SAS; nothing was pinned.
    Rejected,
}

/// Pinned peer-key storage. Production uses the OS keychain; tests use an
/// in-memory implementation.
pub trait PeerPinStore {
    fn pinned_key(&self, fingerprint_hex: &str) -> Result<Option<PublicKey>, DiscoveryError>;
    fn pin_key(&self, fingerprint_hex: &str, key: &PublicKey) -> Result<(), DiscoveryError>;
    fn unpin(&self, fingerprint_hex: &str) -> Result<(), DiscoveryError>;
}

/// One pairing attempt: the endpoint discovered over mDNS plus the peer's
/// X25519 key from the handshake.
#[derive(Clone)]
pub struct PairingSession {
    endpoint: LanEndpoint,
    peer_public: PublicKey,
    sas: String,
}

impl PairingSession {
    /// Begin a pairing attempt. The endpoint is validated before any SAS is
    /// shown so a malformed mDNS record cannot reach the trust store.
    pub fn begin(
        endpoint: LanEndpoint,
        local_public: PublicKey,
        peer_public: PublicKey,
    ) -> Result<Self, DiscoveryError> {
        endpoint.validate()?;
        let fingerprint = compute_combined_fingerprint(&local_public, &peer_public);
        let sas = fingerprint_to_sas_string(&fingerprint);
        Ok(Self {
            endpoint,
            peer_public,
            sas,
        })
    }

    pub fn endpoint(&self) -> &LanEndpoint {
        &self.endpoint
    }

    /// Combined-fingerprint SAS, identical on both peers.
    pub fn sas(&self) -> &str {
        &self.sas
    }

    /// Apply the user's SAS decision. A pinned key that differs from the
    /// presented key is a hard error — never overwrite a pin.
    pub fn confirm(
        &self,
        store: &dyn PeerPinStore,
        accepted: bool,
    ) -> Result<PairingStatus, DiscoveryError> {
        if !accepted {
            return Ok(PairingStatus::Rejected);
        }
        match store.pinned_key(&self.endpoint.fingerprint_hex)? {
            Some(pinned) if pinned != self.peer_public => Err(DiscoveryError::PeerKeyMismatch),
            Some(_) => Ok(PairingStatus::AlreadyTrusted),
            None => {
                store.pin_key(&self.endpoint.fingerprint_hex, &self.peer_public)?;
                Ok(PairingStatus::Trusted)
            }
        }
    }

    /// Silent reconnect check: true only when the presented key equals the pin.
    pub fn is_known_peer(
        endpoint: &LanEndpoint,
        peer_public: &PublicKey,
        store: &dyn PeerPinStore,
    ) -> Result<bool, DiscoveryError> {
        endpoint.validate()?;
        Ok(store.pinned_key(&endpoint.fingerprint_hex)?.as_ref() == Some(peer_public))
    }
}

/// Trusted peer key for a silent reconnect, ready for
/// `transport::quic::QuicClientConfig::expected_peer` (`None` = first pairing,
/// SAS must be confirmed before data channels unlock).
pub fn expected_peer(
    store: &dyn PeerPinStore,
    endpoint: &LanEndpoint,
) -> Result<Option<[u8; 32]>, DiscoveryError> {
    endpoint.validate()?;
    Ok(store
        .pinned_key(&endpoint.fingerprint_hex)?
        .map(|key| key.0))
}

/// OS-keychain pin store (`KWallet` / `Secret Service` / `Credential Manager` /
/// `Keychain`), one entry per discovered fingerprint.
pub struct KeychainPeerPins;

impl KeychainPeerPins {
    pub fn new() -> Self {
        Self
    }

    fn entry(fingerprint_hex: &str) -> Result<Entry, DiscoveryError> {
        if !is_discovery_fingerprint(fingerprint_hex) {
            return Err(DiscoveryError::InvalidEndpoint(
                "fingerprint must be 16 lowercase hex chars".into(),
            ));
        }
        Entry::new(SERVICE, &format!("{PEER_PREFIX}{fingerprint_hex}"))
            .map_err(|e| DiscoveryError::Keychain(e.to_string()))
    }
}

impl Default for KeychainPeerPins {
    fn default() -> Self {
        Self::new()
    }
}

impl PeerPinStore for KeychainPeerPins {
    fn pinned_key(&self, fingerprint_hex: &str) -> Result<Option<PublicKey>, DiscoveryError> {
        let entry = Self::entry(fingerprint_hex)?;
        match entry.get_password() {
            Ok(encoded) => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| DiscoveryError::Keychain("invalid pinned key encoding".into()))?;
                PublicKey::from_slice(&bytes)
                    .map(Some)
                    .map_err(|_| DiscoveryError::Keychain("invalid pinned key length".into()))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(DiscoveryError::Keychain(e.to_string())),
        }
    }

    fn pin_key(&self, fingerprint_hex: &str, key: &PublicKey) -> Result<(), DiscoveryError> {
        let entry = Self::entry(fingerprint_hex)?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(key.as_bytes());
        entry
            .set_password(&encoded)
            .map_err(|e| DiscoveryError::Keychain(e.to_string()))
    }

    fn unpin(&self, fingerprint_hex: &str) -> Result<(), DiscoveryError> {
        let entry = Self::entry(fingerprint_hex)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(DiscoveryError::Keychain(e.to_string())),
        }
    }
}
