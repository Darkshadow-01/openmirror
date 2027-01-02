// QR Pairing payload and the token-authenticated Pairing handshake.
//
// QR payload is JSON with base64url (no padding) byte fields; see docs/protocol-v1.md.
// Pairing messages travel as JSON payloads inside wire FrameKind::Pairing frames.

use rand::RngCore;
use ring::{digest, hmac};
use serde::{Deserialize, Serialize};

use crate::codec::{b64_32, b64_32_opt, b64_public_key, b64_token};
use crate::crypto::fingerprint::{
    compute_combined_fingerprint, fingerprint_to_sas_digits, fingerprint_to_sas_string, Fingerprint,
};
use crate::crypto::kex::{compute_shared_secret, SharedSecret};
use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::error::ProtocolError;
use crate::session::SessionKeys;
use crate::trust::{Endpoint, TrustedPeer};

pub const PROTOCOL_VERSION: u8 = 1;
pub const PAIRING_TOKEN_LEN: usize = 16;
pub const DEFAULT_PAIRING_TTL_SECS: u64 = 120;
pub const MAX_PAIRING_TTL_SECS: u64 = 300;

pub(crate) const AUTH_LEN: usize = 32;

const PAIRING_TRANSCRIPT_DOMAIN: &[u8] = b"openmirror-v1-pairing-transcript";
const TOKEN_PROOF_DOMAIN: &[u8] = b"openmirror-v1-token-proof";
const CONFIRM_DOMAIN: &[u8] = b"openmirror-v1-confirm";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Host,
    Companion,
}

impl Role {
    pub fn opposite(self) -> Self {
        match self {
            Self::Host => Self::Companion,
            Self::Companion => Self::Host,
        }
    }

    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Host => 0,
            Self::Companion => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingPayload {
    pub version: u8,
    pub address: String,
    pub port: u16,
    #[serde(with = "b64_token")]
    pub token: [u8; PAIRING_TOKEN_LEN],
    pub issued_at: u64,
    pub expires_at: u64,
    #[serde(with = "b64_public_key")]
    pub host_public_key: PublicKey,
}

impl PairingPayload {
    pub fn generate(
        address: impl Into<String>,
        port: u16,
        host_public_key: PublicKey,
        now_unix: u64,
    ) -> Result<Self, ProtocolError> {
        let mut token = [0u8; PAIRING_TOKEN_LEN];
        rand::thread_rng().fill_bytes(&mut token);
        Self::with_token(
            address,
            port,
            host_public_key,
            token,
            now_unix,
            DEFAULT_PAIRING_TTL_SECS,
        )
    }

    pub fn with_token(
        address: impl Into<String>,
        port: u16,
        host_public_key: PublicKey,
        token: [u8; PAIRING_TOKEN_LEN],
        issued_at: u64,
        ttl_secs: u64,
    ) -> Result<Self, ProtocolError> {
        if ttl_secs == 0 || ttl_secs > MAX_PAIRING_TTL_SECS {
            return Err(ProtocolError::InvalidPayload(format!(
                "TTL must be between 1 and {MAX_PAIRING_TTL_SECS} seconds"
            )));
        }
        let expires_at = issued_at
            .checked_add(ttl_secs)
            .ok_or_else(|| ProtocolError::InvalidPayload("expiry overflow".into()))?;
        let payload = Self {
            version: PROTOCOL_VERSION,
            address: address.into(),
            port,
            token,
            issued_at,
            expires_at,
            host_public_key,
        };
        payload.validate_structure()?;
        Ok(payload)
    }

    pub fn encode(&self) -> Result<String, ProtocolError> {
        self.validate_structure()?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn decode(encoded: &str) -> Result<Self, ProtocolError> {
        let payload: Self = serde_json::from_str(encoded)
            .map_err(|e| ProtocolError::InvalidPayload(e.to_string()))?;
        payload.validate_structure()?;
        Ok(payload)
    }

    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        if self.address.is_empty() {
            return Err(ProtocolError::InvalidPayload("empty host address".into()));
        }
        if self.port == 0 {
            return Err(ProtocolError::InvalidPayload(
                "port must not be zero".into(),
            ));
        }
        if self.expires_at <= self.issued_at {
            return Err(ProtocolError::InvalidPayload(
                "expiry must be after issue time".into(),
            ));
        }
        if self.expires_at - self.issued_at > MAX_PAIRING_TTL_SECS {
            return Err(ProtocolError::InvalidPayload(
                "pairing token TTL is too long".into(),
            ));
        }
        Ok(())
    }

    pub fn is_expired(&self, now_unix: u64) -> bool {
        now_unix >= self.expires_at
    }

    pub fn validate(&self, now_unix: u64) -> Result<(), ProtocolError> {
        self.validate_structure()?;
        if self.is_expired(now_unix) {
            return Err(ProtocolError::PairingExpired);
        }
        Ok(())
    }

    pub fn endpoint(&self) -> Endpoint {
        Endpoint {
            address: self.address.clone(),
            port: self.port,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingHello {
    pub version: u8,
    pub role: Role,
    #[serde(with = "b64_public_key")]
    pub identity_public_key: PublicKey,
    #[serde(with = "b64_public_key")]
    pub ephemeral_public_key: PublicKey,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "b64_32_opt")]
    pub token_proof: Option<[u8; AUTH_LEN]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingResponse {
    pub version: u8,
    pub role: Role,
    #[serde(with = "b64_public_key")]
    pub identity_public_key: PublicKey,
    #[serde(with = "b64_public_key")]
    pub ephemeral_public_key: PublicKey,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "b64_32_opt")]
    pub token_proof: Option<[u8; AUTH_LEN]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingConfirm {
    pub version: u8,
    pub role: Role,
    pub sas_confirmed: bool,
    #[serde(with = "b64_32")]
    pub confirm_mac: [u8; AUTH_LEN],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PairingMessage {
    Hello(PairingHello),
    Response(PairingResponse),
    Confirm(PairingConfirm),
}

pub fn encode_pairing_message(message: &PairingMessage) -> Result<Vec<u8>, ProtocolError> {
    Ok(serde_json::to_vec(message)?)
}

pub fn decode_pairing_message(bytes: &[u8]) -> Result<PairingMessage, ProtocolError> {
    Ok(serde_json::from_slice(bytes)?)
}

fn sha256(data: &[u8]) -> [u8; AUTH_LEN] {
    let digest = digest::digest(&digest::SHA256, data);
    let mut out = [0u8; AUTH_LEN];
    out.copy_from_slice(digest.as_ref());
    out
}

pub(crate) fn transcript_hash(
    domain: &[u8],
    host_identity: &PublicKey,
    host_ephemeral: &PublicKey,
    companion_identity: &PublicKey,
    companion_ephemeral: &PublicKey,
    device_name: Option<&str>,
) -> [u8; AUTH_LEN] {
    let device_name = device_name.unwrap_or("");
    let mut data = Vec::with_capacity(domain.len() + 4 * 32 + device_name.len());
    data.extend_from_slice(domain);
    data.extend_from_slice(host_identity.as_bytes());
    data.extend_from_slice(host_ephemeral.as_bytes());
    data.extend_from_slice(companion_identity.as_bytes());
    data.extend_from_slice(companion_ephemeral.as_bytes());
    data.extend_from_slice(device_name.as_bytes());
    sha256(&data)
}

fn token_proof_message(role: Role, identity: &PublicKey, ephemeral: &PublicKey) -> Vec<u8> {
    let mut msg = Vec::with_capacity(TOKEN_PROOF_DOMAIN.len() + 1 + 64);
    msg.extend_from_slice(TOKEN_PROOF_DOMAIN);
    msg.push(role.code());
    msg.extend_from_slice(identity.as_bytes());
    msg.extend_from_slice(ephemeral.as_bytes());
    msg
}

pub(crate) fn token_proof(
    token: &[u8; PAIRING_TOKEN_LEN],
    role: Role,
    identity: &PublicKey,
    ephemeral: &PublicKey,
) -> [u8; AUTH_LEN] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, token);
    let msg = token_proof_message(role, identity, ephemeral);
    let tag = hmac::sign(&key, &msg);
    let mut out = [0u8; AUTH_LEN];
    out.copy_from_slice(tag.as_ref());
    out
}

fn verify_token_proof(
    token: &[u8; PAIRING_TOKEN_LEN],
    role: Role,
    identity: &PublicKey,
    ephemeral: &PublicKey,
    proof: &[u8; AUTH_LEN],
) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, token);
    let msg = token_proof_message(role, identity, ephemeral);
    hmac::verify(&key, &msg, proof).is_ok()
}

fn confirm_message(transcript: &[u8; AUTH_LEN], role: Role, sas_confirmed: bool) -> Vec<u8> {
    let mut msg = Vec::with_capacity(CONFIRM_DOMAIN.len() + 32 + 2);
    msg.extend_from_slice(CONFIRM_DOMAIN);
    msg.extend_from_slice(transcript);
    msg.push(role.code());
    msg.push(u8::from(sas_confirmed));
    msg
}

pub(crate) fn confirm_mac(
    static_shared: &SharedSecret,
    transcript: &[u8; AUTH_LEN],
    role: Role,
    sas_confirmed: bool,
) -> [u8; AUTH_LEN] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, static_shared.as_bytes());
    let msg = confirm_message(transcript, role, sas_confirmed);
    let tag = hmac::sign(&key, &msg);
    let mut out = [0u8; AUTH_LEN];
    out.copy_from_slice(tag.as_ref());
    out
}

pub(crate) fn verify_confirm_mac(
    static_shared: &SharedSecret,
    transcript: &[u8; AUTH_LEN],
    role: Role,
    sas_confirmed: bool,
    mac: &[u8; AUTH_LEN],
) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, static_shared.as_bytes());
    let msg = confirm_message(transcript, role, sas_confirmed);
    hmac::verify(&key, &msg, mac).is_ok()
}

pub struct PairingHost {
    identity: KeyPair,
    ephemeral: KeyPair,
    /// `Some` for QR pairing (token-gated), `None` for USB pairing (SAS-gated).
    payload: Option<PairingPayload>,
    peer_identity: Option<PublicKey>,
    static_shared: Option<SharedSecret>,
    session_keys: Option<SessionKeys>,
    transcript: Option<[u8; AUTH_LEN]>,
    fingerprint: Option<Fingerprint>,
    paired_at: u64,
    local_confirmed: bool,
    peer_confirmed: bool,
}

impl PairingHost {
    pub fn new(identity: KeyPair, payload: PairingPayload) -> Result<Self, ProtocolError> {
        Self::new_with_ephemeral(identity, payload, KeyPair::generate())
    }

    pub fn new_with_ephemeral(
        identity: KeyPair,
        payload: PairingPayload,
        ephemeral: KeyPair,
    ) -> Result<Self, ProtocolError> {
        payload.validate_structure()?;
        if payload.host_public_key != identity.public() {
            return Err(ProtocolError::HostKeyMismatch);
        }
        Ok(Self {
            identity,
            ephemeral,
            payload: Some(payload),
            peer_identity: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            fingerprint: None,
            paired_at: 0,
            local_confirmed: false,
            peer_confirmed: false,
        })
    }

    /// USB pairing has no QR payload/token; both users confirm the SAS instead.
    pub fn new_usb(identity: KeyPair) -> Result<Self, ProtocolError> {
        Self::new_usb_with_ephemeral(identity, KeyPair::generate())
    }

    pub fn new_usb_with_ephemeral(
        identity: KeyPair,
        ephemeral: KeyPair,
    ) -> Result<Self, ProtocolError> {
        Ok(Self {
            identity,
            ephemeral,
            payload: None,
            peer_identity: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            fingerprint: None,
            paired_at: 0,
            local_confirmed: false,
            peer_confirmed: false,
        })
    }

    pub fn payload(&self) -> Option<&PairingPayload> {
        self.payload.as_ref()
    }

    pub fn peer_identity(&self) -> Option<PublicKey> {
        self.peer_identity
    }

    pub fn handle_hello(
        &mut self,
        hello: &PairingHello,
        now_unix: u64,
    ) -> Result<PairingResponse, ProtocolError> {
        if self.peer_identity.is_some() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if hello.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(hello.version));
        }
        if hello.role != Role::Companion {
            return Err(ProtocolError::UnexpectedMessage);
        }
        match &self.payload {
            Some(payload) => {
                payload.validate(now_unix)?;
                let Some(proof) = hello.token_proof.as_ref() else {
                    return Err(ProtocolError::InvalidTokenProof);
                };
                if !verify_token_proof(
                    &payload.token,
                    Role::Companion,
                    &hello.identity_public_key,
                    &hello.ephemeral_public_key,
                    proof,
                ) {
                    return Err(ProtocolError::InvalidTokenProof);
                }
            }
            None => {
                if hello.token_proof.is_some() {
                    return Err(ProtocolError::UnexpectedMessage);
                }
            }
        }

        let ephemeral_shared =
            compute_shared_secret(self.ephemeral.private(), &hello.ephemeral_public_key)?;
        let session_keys = SessionKeys::derive(&ephemeral_shared)?;
        let static_shared =
            compute_shared_secret(self.identity.private(), &hello.identity_public_key)?;
        let host_public = self.identity.public();
        let host_ephemeral = self.ephemeral.public();
        let transcript = transcript_hash(
            PAIRING_TRANSCRIPT_DOMAIN,
            &host_public,
            &host_ephemeral,
            &hello.identity_public_key,
            &hello.ephemeral_public_key,
            hello.device_name.as_deref(),
        );
        let fingerprint = compute_combined_fingerprint(&host_public, &hello.identity_public_key);
        let proof = self
            .payload
            .as_ref()
            .map(|payload| token_proof(&payload.token, Role::Host, &host_public, &host_ephemeral));

        self.peer_identity = Some(hello.identity_public_key);
        self.static_shared = Some(static_shared);
        self.session_keys = Some(session_keys);
        self.transcript = Some(transcript);
        self.fingerprint = Some(fingerprint);
        self.paired_at = now_unix;

        Ok(PairingResponse {
            version: PROTOCOL_VERSION,
            role: Role::Host,
            identity_public_key: host_public,
            ephemeral_public_key: host_ephemeral,
            token_proof: proof,
        })
    }

    pub fn fingerprint(&self) -> Result<Fingerprint, ProtocolError> {
        self.fingerprint.ok_or(ProtocolError::HandshakeIncomplete)
    }

    pub fn sas(&self) -> Result<String, ProtocolError> {
        Ok(fingerprint_to_sas_string(&self.fingerprint()?))
    }

    pub fn sas_digits(&self) -> Result<String, ProtocolError> {
        Ok(fingerprint_to_sas_digits(&self.fingerprint()?))
    }

    pub fn confirm_sas(&mut self) -> Result<PairingConfirm, ProtocolError> {
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.local_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        let mac = confirm_mac(static_shared, &transcript, Role::Host, true);
        self.local_confirmed = true;
        Ok(PairingConfirm {
            version: PROTOCOL_VERSION,
            role: Role::Host,
            sas_confirmed: true,
            confirm_mac: mac,
        })
    }

    pub fn handle_confirm(&mut self, confirm: &PairingConfirm) -> Result<(), ProtocolError> {
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.peer_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if confirm.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(confirm.version));
        }
        if confirm.role != Role::Companion {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if !confirm.sas_confirmed {
            return Err(ProtocolError::SasNotConfirmed);
        }
        if !verify_confirm_mac(
            static_shared,
            &transcript,
            Role::Companion,
            true,
            &confirm.confirm_mac,
        ) {
            return Err(ProtocolError::KeyConfirmationFailed);
        }
        self.peer_confirmed = true;
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.local_confirmed && self.peer_confirmed
    }

    pub fn trusted_peer(&self) -> Option<TrustedPeer> {
        if !self.is_complete() {
            return None;
        }
        Some(TrustedPeer {
            public_key: self.peer_identity?,
            name: String::new(),
            endpoint: None,
            paired_at: self.paired_at,
        })
    }

    pub fn session_keys(&self) -> Result<SessionKeys, ProtocolError> {
        if !self.is_complete() {
            return Err(ProtocolError::HandshakeIncomplete);
        }
        self.session_keys
            .clone()
            .ok_or(ProtocolError::HandshakeIncomplete)
    }
}

pub struct PairingCompanion {
    identity: KeyPair,
    ephemeral: KeyPair,
    /// `Some` for QR pairing, `None` for USB pairing.
    payload: Option<PairingPayload>,
    device_name: Option<String>,
    host_identity: Option<PublicKey>,
    host_ephemeral: Option<PublicKey>,
    static_shared: Option<SharedSecret>,
    session_keys: Option<SessionKeys>,
    transcript: Option<[u8; AUTH_LEN]>,
    fingerprint: Option<Fingerprint>,
    paired_at: u64,
    local_confirmed: bool,
    peer_confirmed: bool,
}

impl PairingCompanion {
    pub fn new(
        identity: KeyPair,
        payload: PairingPayload,
        now_unix: u64,
    ) -> Result<Self, ProtocolError> {
        Self::new_with_ephemeral(identity, payload, now_unix, KeyPair::generate())
    }

    pub fn new_with_ephemeral(
        identity: KeyPair,
        payload: PairingPayload,
        now_unix: u64,
        ephemeral: KeyPair,
    ) -> Result<Self, ProtocolError> {
        payload.validate(now_unix)?;
        let host_identity = Some(payload.host_public_key);
        Ok(Self {
            identity,
            ephemeral,
            payload: Some(payload),
            device_name: None,
            host_identity,
            host_ephemeral: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            fingerprint: None,
            paired_at: now_unix,
            local_confirmed: false,
            peer_confirmed: false,
        })
    }

    /// USB pairing has no QR payload/token; the Host identity comes from the response
    /// and is pinned only after both sides confirm the matching SAS.
    pub fn new_usb(identity: KeyPair, now_unix: u64) -> Result<Self, ProtocolError> {
        Self::new_usb_with_ephemeral(identity, now_unix, KeyPair::generate())
    }

    pub fn new_usb_with_ephemeral(
        identity: KeyPair,
        now_unix: u64,
        ephemeral: KeyPair,
    ) -> Result<Self, ProtocolError> {
        Ok(Self {
            identity,
            ephemeral,
            payload: None,
            device_name: None,
            host_identity: None,
            host_ephemeral: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            fingerprint: None,
            paired_at: now_unix,
            local_confirmed: false,
            peer_confirmed: false,
        })
    }

    pub fn with_device_name(mut self, device_name: impl Into<String>) -> Self {
        self.device_name = Some(device_name.into());
        self
    }

    pub fn payload(&self) -> Option<&PairingPayload> {
        self.payload.as_ref()
    }

    pub fn host_identity(&self) -> Option<PublicKey> {
        self.host_identity
    }

    pub fn hello(&self) -> PairingHello {
        let identity_public_key = self.identity.public();
        let ephemeral_public_key = self.ephemeral.public();
        PairingHello {
            version: PROTOCOL_VERSION,
            role: Role::Companion,
            identity_public_key,
            ephemeral_public_key,
            token_proof: self.payload.as_ref().map(|payload| {
                token_proof(
                    &payload.token,
                    Role::Companion,
                    &identity_public_key,
                    &ephemeral_public_key,
                )
            }),
            device_name: self.device_name.clone(),
        }
    }

    pub fn handle_response(&mut self, response: &PairingResponse) -> Result<(), ProtocolError> {
        if self.host_ephemeral.is_some() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if response.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(response.version));
        }
        if response.role != Role::Host {
            return Err(ProtocolError::UnexpectedMessage);
        }
        match &self.payload {
            Some(payload) => {
                if response.identity_public_key != payload.host_public_key {
                    return Err(ProtocolError::HostKeyMismatch);
                }
                let Some(proof) = response.token_proof.as_ref() else {
                    return Err(ProtocolError::InvalidTokenProof);
                };
                if !verify_token_proof(
                    &payload.token,
                    Role::Host,
                    &response.identity_public_key,
                    &response.ephemeral_public_key,
                    proof,
                ) {
                    return Err(ProtocolError::InvalidTokenProof);
                }
            }
            None => {
                if response.token_proof.is_some() {
                    return Err(ProtocolError::UnexpectedMessage);
                }
            }
        }

        let ephemeral_shared =
            compute_shared_secret(self.ephemeral.private(), &response.ephemeral_public_key)?;
        let session_keys = SessionKeys::derive(&ephemeral_shared)?;
        let static_shared =
            compute_shared_secret(self.identity.private(), &response.identity_public_key)?;
        let companion_public = self.identity.public();
        let companion_ephemeral = self.ephemeral.public();
        let transcript = transcript_hash(
            PAIRING_TRANSCRIPT_DOMAIN,
            &response.identity_public_key,
            &response.ephemeral_public_key,
            &companion_public,
            &companion_ephemeral,
            self.device_name.as_deref(),
        );
        let fingerprint =
            compute_combined_fingerprint(&response.identity_public_key, &companion_public);

        self.host_identity = Some(response.identity_public_key);
        self.host_ephemeral = Some(response.ephemeral_public_key);
        self.static_shared = Some(static_shared);
        self.session_keys = Some(session_keys);
        self.transcript = Some(transcript);
        self.fingerprint = Some(fingerprint);
        Ok(())
    }

    pub fn fingerprint(&self) -> Result<Fingerprint, ProtocolError> {
        self.fingerprint.ok_or(ProtocolError::HandshakeIncomplete)
    }

    pub fn sas(&self) -> Result<String, ProtocolError> {
        Ok(fingerprint_to_sas_string(&self.fingerprint()?))
    }

    pub fn sas_digits(&self) -> Result<String, ProtocolError> {
        Ok(fingerprint_to_sas_digits(&self.fingerprint()?))
    }

    pub fn confirm_sas(&mut self) -> Result<PairingConfirm, ProtocolError> {
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.local_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        let mac = confirm_mac(static_shared, &transcript, Role::Companion, true);
        self.local_confirmed = true;
        Ok(PairingConfirm {
            version: PROTOCOL_VERSION,
            role: Role::Companion,
            sas_confirmed: true,
            confirm_mac: mac,
        })
    }

    pub fn handle_confirm(&mut self, confirm: &PairingConfirm) -> Result<(), ProtocolError> {
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.peer_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if confirm.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(confirm.version));
        }
        if confirm.role != Role::Host {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if !confirm.sas_confirmed {
            return Err(ProtocolError::SasNotConfirmed);
        }
        if !verify_confirm_mac(
            static_shared,
            &transcript,
            Role::Host,
            true,
            &confirm.confirm_mac,
        ) {
            return Err(ProtocolError::KeyConfirmationFailed);
        }
        self.peer_confirmed = true;
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.local_confirmed && self.peer_confirmed
    }

    pub fn trusted_peer(&self) -> Option<TrustedPeer> {
        if !self.is_complete() {
            return None;
        }
        Some(TrustedPeer {
            public_key: self.host_identity?,
            name: String::new(),
            endpoint: self.payload.as_ref().map(|payload| payload.endpoint()),
            paired_at: self.paired_at,
        })
    }

    pub fn session_keys(&self) -> Result<SessionKeys, ProtocolError> {
        if !self.is_complete() {
            return Err(ProtocolError::HandshakeIncomplete);
        }
        self.session_keys
            .clone()
            .ok_or(ProtocolError::HandshakeIncomplete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_json_format_is_stable_for_kotlin() {
        let mut private = [0u8; 32];
        private[0] = 1;
        private[31] = 1;
        let public = KeyPair::from_private_bytes(private).public();
        let payload = PairingPayload::with_token(
            "192.168.1.20",
            47654,
            public,
            [0x11; PAIRING_TOKEN_LEN],
            1_700_000_000,
            120,
        )
        .unwrap();
        assert_eq!(
            payload.encode().unwrap(),
            r#"{"version":1,"address":"192.168.1.20","port":47654,"token":"EREREREREREREREREREREQ","issued_at":1700000000,"expires_at":1700000120,"host_public_key":"_TOE4TKtAqVsePRVR-5AA43HkAK5DSntkOCO7nYq5xU"}"#
        );
    }

    #[test]
    fn handshake_message_json_is_flat_internally_tagged() {
        let key = KeyPair::generate().public();
        let message = PairingMessage::Hello(PairingHello {
            version: PROTOCOL_VERSION,
            role: Role::Companion,
            identity_public_key: key,
            ephemeral_public_key: key,
            token_proof: Some([0u8; AUTH_LEN]),
            device_name: None,
        });
        let bytes = encode_pairing_message(&message).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["type"], "hello");
        assert_eq!(value["role"], "companion");
        assert_eq!(value["version"], 1);
        assert!(value.get("payload").is_none());
        assert_eq!(decode_pairing_message(&bytes).unwrap(), message);
    }

    #[test]
    fn payload_expiry_boundaries_and_bad_ttl() {
        let key = KeyPair::generate().public();
        let payload = PairingPayload::with_token("10.0.0.2", 5000, key, [7u8; 16], 100, 5).unwrap();
        assert_eq!(payload.expires_at, 105);
        assert!(!payload.is_expired(104));
        assert!(payload.is_expired(105));
        assert!(matches!(
            payload.validate(105),
            Err(ProtocolError::PairingExpired)
        ));
        assert!(PairingPayload::with_token("10.0.0.2", 5000, key, [7u8; 16], 100, 0).is_err());
        assert!(PairingPayload::with_token(
            "10.0.0.2",
            5000,
            key,
            [7u8; 16],
            100,
            MAX_PAIRING_TTL_SECS + 1
        )
        .is_err());

        let mut wrong_version = payload.clone();
        wrong_version.version = 2;
        assert!(matches!(
            wrong_version.validate(100),
            Err(ProtocolError::UnsupportedVersion(2))
        ));
        let mut wrong_address = payload.clone();
        wrong_address.address.clear();
        assert!(wrong_address.validate(100).is_err());
        let mut wrong_port = payload;
        wrong_port.port = 0;
        assert!(wrong_port.validate(100).is_err());
    }
}
