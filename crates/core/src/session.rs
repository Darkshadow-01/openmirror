// Authenticated reconnect handshake, per-session keys, encrypted frame envelope, and state machine.
//
// Encrypted envelope payload: [8B LE seq][ciphertext][16B tag].
// Nonce: Nonce::from_seq_and_stream(seq, direction.stream_id()).
// AAD: b"openmirror-v1-frame" || [frame kind byte] || [direction byte] || [seq LE 8B].

use serde::{Deserialize, Serialize};

use crate::codec::{b64_32, b64_public_key};
use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce, TAG_LEN};
use crate::crypto::kdf::{derive_session_keys, EncryptionKey};
use crate::crypto::kex::{compute_shared_secret, SharedSecret};
use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::error::{CryptoError, ProtocolError};
use crate::pairing::{
    confirm_mac, transcript_hash, verify_confirm_mac, Role, AUTH_LEN, PROTOCOL_VERSION,
};
use crate::replay::ReplayGuard;
use crate::trust::{TrustStore, TrustedPeer};
use crate::wire::{Frame, FrameKind, MAX_FRAME_SIZE};

const SESSION_TRANSCRIPT_DOMAIN: &[u8] = b"openmirror-v1-session-transcript";
const FRAME_AAD_DOMAIN: &[u8] = b"openmirror-v1-frame";
const ENVELOPE_SEQ_LEN: usize = 8;
const MAX_ENVELOPE_PAYLOAD: usize = MAX_FRAME_SIZE;
const MAX_PLAINTEXT_LEN: usize = MAX_FRAME_SIZE - ENVELOPE_SEQ_LEN - TAG_LEN;

#[derive(Clone)]
pub struct SessionKeys {
    /// Host -> Companion, HKDF label `openmirror-v1-s2d-enc`.
    pub host_to_companion: EncryptionKey,
    /// Companion -> Host, HKDF label `openmirror-v1-d2s-enc`.
    pub companion_to_host: EncryptionKey,
}

impl SessionKeys {
    pub fn derive(shared_secret: &SharedSecret) -> Result<Self, CryptoError> {
        let (d2s, s2d) = derive_session_keys(shared_secret)?;
        Ok(Self {
            host_to_companion: s2d,
            companion_to_host: d2s,
        })
    }

    pub fn key_for_direction(&self, direction: Direction) -> &EncryptionKey {
        match direction {
            Direction::HostToCompanion => &self.host_to_companion,
            Direction::CompanionToHost => &self.companion_to_host,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    HostToCompanion,
    CompanionToHost,
}

impl Direction {
    pub fn stream_id(self) -> u32 {
        match self {
            Self::HostToCompanion => 1,
            Self::CompanionToHost => 2,
        }
    }

    pub fn code(self) -> u8 {
        self.stream_id() as u8
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::HostToCompanion => Self::CompanionToHost,
            Self::CompanionToHost => Self::HostToCompanion,
        }
    }

    pub fn outgoing(role: Role) -> Self {
        match role {
            Role::Host => Self::HostToCompanion,
            Role::Companion => Self::CompanionToHost,
        }
    }

    pub fn incoming(role: Role) -> Self {
        Self::outgoing(role).opposite()
    }
}

fn frame_aad(kind: FrameKind, direction: Direction, seq: u64) -> Vec<u8> {
    let mut aad = Vec::with_capacity(FRAME_AAD_DOMAIN.len() + 1 + 1 + ENVELOPE_SEQ_LEN);
    aad.extend_from_slice(FRAME_AAD_DOMAIN);
    aad.push(kind as u8);
    aad.push(direction.code());
    aad.extend_from_slice(&seq.to_le_bytes());
    aad
}

pub struct EncryptedSession {
    keys: SessionKeys,
    local_role: Role,
    send_seq: u64,
    replay: ReplayGuard,
}

impl EncryptedSession {
    pub fn new(keys: SessionKeys, local_role: Role) -> Self {
        Self {
            keys,
            local_role,
            send_seq: 0,
            replay: ReplayGuard::new(),
        }
    }

    pub fn from_shared_secret(
        shared_secret: &SharedSecret,
        local_role: Role,
    ) -> Result<Self, ProtocolError> {
        Ok(Self::new(SessionKeys::derive(shared_secret)?, local_role))
    }

    pub fn seal(&mut self, frame: &Frame) -> Result<Frame, ProtocolError> {
        if frame.payload.len() > MAX_PLAINTEXT_LEN {
            return Err(ProtocolError::FrameTooLarge(frame.payload.len()));
        }
        let seq = self
            .send_seq
            .checked_add(1)
            .ok_or(ProtocolError::SequenceExhausted)?;
        let direction = Direction::outgoing(self.local_role);
        let key = self.keys.key_for_direction(direction);
        let nonce = Nonce::from_seq_and_stream(seq, direction.stream_id());
        let aad = frame_aad(frame.kind, direction, seq);
        let ciphertext = encrypt(key, &nonce, &aad, &frame.payload)?;

        let mut payload = Vec::with_capacity(ENVELOPE_SEQ_LEN + ciphertext.data.len() + TAG_LEN);
        payload.extend_from_slice(&seq.to_le_bytes());
        payload.extend_from_slice(&ciphertext.data);
        payload.extend_from_slice(&ciphertext.tag);
        self.send_seq = seq;
        Ok(Frame {
            kind: frame.kind,
            payload,
        })
    }

    pub fn open(&mut self, frame: &Frame) -> Result<Frame, ProtocolError> {
        if frame.payload.len() > MAX_ENVELOPE_PAYLOAD {
            return Err(ProtocolError::FrameTooLarge(frame.payload.len()));
        }
        if frame.payload.len() < ENVELOPE_SEQ_LEN + TAG_LEN {
            return Err(ProtocolError::MalformedFrame(
                "encrypted frame is too short".into(),
            ));
        }
        let mut seq_bytes = [0u8; ENVELOPE_SEQ_LEN];
        seq_bytes.copy_from_slice(&frame.payload[..ENVELOPE_SEQ_LEN]);
        let seq = u64::from_le_bytes(seq_bytes);
        let data_end = frame.payload.len() - TAG_LEN;
        let data = frame.payload[ENVELOPE_SEQ_LEN..data_end].to_vec();
        let mut tag = [0u8; TAG_LEN];
        tag.copy_from_slice(&frame.payload[data_end..]);
        let ciphertext = Ciphertext::new(data, tag);

        let direction = Direction::incoming(self.local_role);
        let key = self.keys.key_for_direction(direction);
        let nonce = Nonce::from_seq_and_stream(seq, direction.stream_id());
        let aad = frame_aad(frame.kind, direction, seq);
        let plaintext = decrypt(key, &nonce, &aad, &ciphertext)?;

        if !self.replay.check(seq, direction.stream_id(), 0) {
            return Err(ProtocolError::ReplayDetected);
        }
        Ok(Frame {
            kind: frame.kind,
            payload: plaintext,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHello {
    pub version: u8,
    pub role: Role,
    #[serde(with = "b64_public_key")]
    pub identity_public_key: PublicKey,
    #[serde(with = "b64_public_key")]
    pub ephemeral_public_key: PublicKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionResponse {
    pub version: u8,
    pub role: Role,
    #[serde(with = "b64_public_key")]
    pub identity_public_key: PublicKey,
    #[serde(with = "b64_public_key")]
    pub ephemeral_public_key: PublicKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionConfirm {
    pub version: u8,
    pub role: Role,
    #[serde(with = "b64_32")]
    pub key_confirmation: [u8; AUTH_LEN],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SessionHandshakeMessage {
    Hello(SessionHello),
    Response(SessionResponse),
    Confirm(SessionConfirm),
}

pub fn encode_session_handshake(
    message: &SessionHandshakeMessage,
) -> Result<Vec<u8>, ProtocolError> {
    Ok(serde_json::to_vec(message)?)
}

pub fn decode_session_handshake(bytes: &[u8]) -> Result<SessionHandshakeMessage, ProtocolError> {
    Ok(serde_json::from_slice(bytes)?)
}

fn session_transcript(
    local_role: Role,
    local_identity: &PublicKey,
    local_ephemeral: &PublicKey,
    peer_identity: &PublicKey,
    peer_ephemeral: &PublicKey,
    device_name: Option<&str>,
) -> [u8; AUTH_LEN] {
    match local_role {
        Role::Host => transcript_hash(
            SESSION_TRANSCRIPT_DOMAIN,
            local_identity,
            local_ephemeral,
            peer_identity,
            peer_ephemeral,
            device_name,
        ),
        Role::Companion => transcript_hash(
            SESSION_TRANSCRIPT_DOMAIN,
            peer_identity,
            peer_ephemeral,
            local_identity,
            local_ephemeral,
            device_name,
        ),
    }
}

pub struct SessionInitiator {
    identity: KeyPair,
    ephemeral: KeyPair,
    local_role: Role,
    peer_identity: PublicKey,
    device_name: Option<String>,
    peer_ephemeral: Option<PublicKey>,
    static_shared: Option<SharedSecret>,
    session_keys: Option<SessionKeys>,
    transcript: Option<[u8; AUTH_LEN]>,
    local_confirmed: bool,
    peer_confirmed: bool,
}

impl SessionInitiator {
    pub fn new(identity: KeyPair, local_role: Role, peer_identity: PublicKey) -> Self {
        Self::new_with_ephemeral(identity, local_role, peer_identity, KeyPair::generate())
    }

    pub fn new_with_ephemeral(
        identity: KeyPair,
        local_role: Role,
        peer_identity: PublicKey,
        ephemeral: KeyPair,
    ) -> Self {
        Self {
            identity,
            ephemeral,
            local_role,
            peer_identity,
            device_name: None,
            peer_ephemeral: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            local_confirmed: false,
            peer_confirmed: false,
        }
    }

    pub fn with_device_name(mut self, device_name: impl Into<String>) -> Self {
        self.device_name = Some(device_name.into());
        self
    }

    pub fn peer_identity(&self) -> PublicKey {
        self.peer_identity
    }

    pub fn hello(&self) -> SessionHello {
        SessionHello {
            version: PROTOCOL_VERSION,
            role: self.local_role,
            identity_public_key: self.identity.public(),
            ephemeral_public_key: self.ephemeral.public(),
            device_name: self.device_name.clone(),
        }
    }

    pub fn handle_response(&mut self, response: &SessionResponse) -> Result<(), ProtocolError> {
        if self.peer_ephemeral.is_some() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if response.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(response.version));
        }
        if response.role != self.local_role.opposite() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if response.identity_public_key != self.peer_identity {
            return Err(ProtocolError::PeerKeyMismatch);
        }

        let ephemeral_shared =
            compute_shared_secret(self.ephemeral.private(), &response.ephemeral_public_key)?;
        let static_shared =
            compute_shared_secret(self.identity.private(), &response.identity_public_key)?;
        let keys = SessionKeys::derive(&ephemeral_shared)?;
        let transcript = session_transcript(
            self.local_role,
            &self.identity.public(),
            &self.ephemeral.public(),
            &response.identity_public_key,
            &response.ephemeral_public_key,
            self.device_name.as_deref(),
        );

        self.peer_ephemeral = Some(response.ephemeral_public_key);
        self.static_shared = Some(static_shared);
        self.session_keys = Some(keys);
        self.transcript = Some(transcript);
        Ok(())
    }

    pub fn confirm(&mut self) -> Result<SessionConfirm, ProtocolError> {
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.local_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        let mac = confirm_mac(static_shared, &transcript, self.local_role, true);
        self.local_confirmed = true;
        Ok(SessionConfirm {
            version: PROTOCOL_VERSION,
            role: self.local_role,
            key_confirmation: mac,
        })
    }

    pub fn handle_confirm(&mut self, confirm: &SessionConfirm) -> Result<(), ProtocolError> {
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.peer_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if confirm.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(confirm.version));
        }
        if confirm.role != self.local_role.opposite() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if !verify_confirm_mac(
            static_shared,
            &transcript,
            confirm.role,
            true,
            &confirm.key_confirmation,
        ) {
            return Err(ProtocolError::KeyConfirmationFailed);
        }
        self.peer_confirmed = true;
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.local_confirmed && self.peer_confirmed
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

pub struct SessionResponder {
    identity: KeyPair,
    ephemeral: KeyPair,
    local_role: Role,
    peer: Option<TrustedPeer>,
    static_shared: Option<SharedSecret>,
    session_keys: Option<SessionKeys>,
    transcript: Option<[u8; AUTH_LEN]>,
    local_confirmed: bool,
    peer_confirmed: bool,
}

impl SessionResponder {
    pub fn new(identity: KeyPair, local_role: Role) -> Self {
        Self::new_with_ephemeral(identity, local_role, KeyPair::generate())
    }

    pub fn new_with_ephemeral(identity: KeyPair, local_role: Role, ephemeral: KeyPair) -> Self {
        Self {
            identity,
            ephemeral,
            local_role,
            peer: None,
            static_shared: None,
            session_keys: None,
            transcript: None,
            local_confirmed: false,
            peer_confirmed: false,
        }
    }

    pub fn peer(&self) -> Option<&TrustedPeer> {
        self.peer.as_ref()
    }

    pub fn handle_hello(
        &mut self,
        hello: &SessionHello,
        trust: &dyn TrustStore,
    ) -> Result<SessionResponse, ProtocolError> {
        if self.peer.is_some() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if hello.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(hello.version));
        }
        if hello.role != self.local_role.opposite() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        let record = trust
            .get(&hello.identity_public_key)
            .ok_or(ProtocolError::UntrustedPeer)?;

        let ephemeral_shared =
            compute_shared_secret(self.ephemeral.private(), &hello.ephemeral_public_key)?;
        let static_shared =
            compute_shared_secret(self.identity.private(), &hello.identity_public_key)?;
        let keys = SessionKeys::derive(&ephemeral_shared)?;
        let transcript = session_transcript(
            self.local_role,
            &self.identity.public(),
            &self.ephemeral.public(),
            &hello.identity_public_key,
            &hello.ephemeral_public_key,
            hello.device_name.as_deref(),
        );

        self.peer = Some(record);
        self.static_shared = Some(static_shared);
        self.session_keys = Some(keys);
        self.transcript = Some(transcript);

        Ok(SessionResponse {
            version: PROTOCOL_VERSION,
            role: self.local_role,
            identity_public_key: self.identity.public(),
            ephemeral_public_key: self.ephemeral.public(),
        })
    }

    pub fn confirm(&mut self) -> Result<SessionConfirm, ProtocolError> {
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.local_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        let mac = confirm_mac(static_shared, &transcript, self.local_role, true);
        self.local_confirmed = true;
        Ok(SessionConfirm {
            version: PROTOCOL_VERSION,
            role: self.local_role,
            key_confirmation: mac,
        })
    }

    pub fn handle_confirm(&mut self, confirm: &SessionConfirm) -> Result<(), ProtocolError> {
        let static_shared = self
            .static_shared
            .as_ref()
            .ok_or(ProtocolError::HandshakeIncomplete)?;
        let transcript = self.transcript.ok_or(ProtocolError::HandshakeIncomplete)?;
        if self.peer_confirmed {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if confirm.version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(confirm.version));
        }
        if confirm.role != self.local_role.opposite() {
            return Err(ProtocolError::UnexpectedMessage);
        }
        if !verify_confirm_mac(
            static_shared,
            &transcript,
            confirm.role,
            true,
            &confirm.key_confirmation,
        ) {
            return Err(ProtocolError::KeyConfirmationFailed);
        }
        self.peer_confirmed = true;
        Ok(())
    }

    pub fn is_complete(&self) -> bool {
        self.local_confirmed && self.peer_confirmed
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionState {
    #[default]
    Disconnected,
    Pairing,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Clone, Debug, Default)]
pub struct SessionStateMachine {
    state: SessionState,
    peer: Option<PublicKey>,
}

impl SessionStateMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn peer(&self) -> Option<PublicKey> {
        self.peer
    }

    pub fn can_send_control(&self) -> bool {
        self.state == SessionState::Connected
    }

    pub fn begin_pairing(&mut self) -> Result<(), ProtocolError> {
        if self.state != SessionState::Disconnected {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Pairing;
        self.peer = None;
        Ok(())
    }

    pub fn pairing_failed(&mut self) -> Result<(), ProtocolError> {
        if self.state != SessionState::Pairing {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Disconnected;
        self.peer = None;
        Ok(())
    }

    pub fn pairing_succeeded(&mut self, peer: PublicKey) -> Result<(), ProtocolError> {
        if self.state != SessionState::Pairing {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Connected;
        self.peer = Some(peer);
        Ok(())
    }

    pub fn begin_connect(
        &mut self,
        peer: PublicKey,
        trust: &dyn TrustStore,
    ) -> Result<(), ProtocolError> {
        if !trust.contains(&peer) {
            return Err(ProtocolError::UntrustedPeer);
        }
        if self.state != SessionState::Disconnected && self.state != SessionState::Reconnecting {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Connecting;
        self.peer = Some(peer);
        Ok(())
    }

    pub fn connected(&mut self) -> Result<(), ProtocolError> {
        if self.state != SessionState::Connecting && self.state != SessionState::Reconnecting {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Connected;
        Ok(())
    }

    /// Host manual/manual-resume path: wait in Reconnecting for a pinned peer to dial in,
    /// without pretending the Host can outbound-dial a LAN Companion.
    pub fn await_reconnect(
        &mut self,
        peer: PublicKey,
        trust: &dyn TrustStore,
    ) -> Result<(), ProtocolError> {
        if !trust.contains(&peer) {
            return Err(ProtocolError::UntrustedPeer);
        }
        if self.state != SessionState::Disconnected && self.state != SessionState::Reconnecting {
            return Err(ProtocolError::InvalidStateTransition);
        }
        self.state = SessionState::Reconnecting;
        self.peer = Some(peer);
        Ok(())
    }

    pub fn connect_failed(&mut self) -> Result<(), ProtocolError> {
        match self.state {
            SessionState::Connecting | SessionState::Reconnecting => {
                self.state = if self.peer.is_some() {
                    SessionState::Reconnecting
                } else {
                    SessionState::Disconnected
                };
                Ok(())
            }
            _ => Err(ProtocolError::InvalidStateTransition),
        }
    }

    pub fn connection_lost(&mut self) {
        if self.state == SessionState::Connected {
            self.state = SessionState::Reconnecting;
        }
    }

    pub fn disconnect(&mut self) {
        self.state = SessionState::Disconnected;
        self.peer = None;
    }

    pub fn forget_peer(&mut self, peer: &PublicKey) {
        if self.peer.as_ref() == Some(peer) {
            self.peer = None;
            self.state = SessionState::Disconnected;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{encode_control, ControlEvent, FrameKind, NavAction};

    fn keys() -> SessionKeys {
        SessionKeys::derive(&SharedSecret([42u8; 32])).unwrap()
    }

    #[test]
    fn encrypted_session_replay_tamper_and_rollback() {
        let mut sender = EncryptedSession::new(keys(), Role::Host);
        let mut receiver = EncryptedSession::new(keys(), Role::Companion);

        let control = Frame {
            kind: FrameKind::Control,
            payload: encode_control(&ControlEvent::Nav(NavAction::Back)).unwrap(),
        };
        let sealed = sender.seal(&control).unwrap();
        let mut seq = [0u8; 8];
        seq.copy_from_slice(&sealed.payload[..8]);
        assert_eq!(u64::from_le_bytes(seq), 1);
        assert_eq!(receiver.open(&sealed).unwrap(), control);
        assert!(matches!(
            receiver.open(&sealed),
            Err(ProtocolError::ReplayDetected)
        ));

        let second = sender
            .seal(&Frame {
                kind: FrameKind::Heartbeat,
                payload: vec![1, 2, 3],
            })
            .unwrap();
        let mut tampered = second.clone();
        tampered.payload[10] ^= 0x80;
        assert!(receiver.open(&tampered).is_err());
        let mut wrong_kind = second.clone();
        wrong_kind.kind = FrameKind::Video;
        assert!(receiver.open(&wrong_kind).is_err());
        assert_eq!(receiver.open(&second).unwrap().payload, vec![1, 2, 3]);
        assert!(matches!(
            receiver.open(&sealed),
            Err(ProtocolError::ReplayDetected)
        ));
    }

    #[test]
    fn fresh_session_rejects_authenticated_seq_zero_envelope() {
        let keys = keys();
        let direction = Direction::HostToCompanion;
        let plaintext = encode_control(&ControlEvent::Nav(NavAction::Back)).unwrap();
        let nonce = Nonce::from_seq_and_stream(0, direction.stream_id());
        let aad = frame_aad(FrameKind::Control, direction, 0);
        let ciphertext =
            encrypt(keys.key_for_direction(direction), &nonce, &aad, &plaintext).unwrap();
        let mut payload = Vec::new();
        payload.extend_from_slice(&0u64.to_le_bytes());
        payload.extend_from_slice(&ciphertext.data);
        payload.extend_from_slice(&ciphertext.tag);
        let seq_zero = Frame {
            kind: FrameKind::Control,
            payload,
        };

        let mut receiver = EncryptedSession::new(keys.clone(), Role::Companion);
        assert!(matches!(
            receiver.open(&seq_zero),
            Err(ProtocolError::ReplayDetected)
        ));

        let mut sender = EncryptedSession::new(keys, Role::Host);
        let first = sender
            .seal(&Frame {
                kind: FrameKind::Control,
                payload: plaintext,
            })
            .unwrap();
        assert_eq!(receiver.open(&first).unwrap().kind, FrameKind::Control);
    }

    #[test]
    fn handshake_message_json_is_flat_internally_tagged() {
        let key = KeyPair::generate().public();
        let message = SessionHandshakeMessage::Hello(SessionHello {
            version: PROTOCOL_VERSION,
            role: Role::Companion,
            identity_public_key: key,
            ephemeral_public_key: key,
            device_name: None,
        });
        let bytes = encode_session_handshake(&message).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["type"], "hello");
        assert_eq!(value["role"], "companion");
        assert!(value.get("payload").is_none());
        assert_eq!(decode_session_handshake(&bytes).unwrap(), message);
    }

    #[test]
    fn state_machine_requires_trust_and_control_only_when_connected() {
        use crate::trust::{InMemoryTrustStore, TrustedPeer};
        let peer = KeyPair::generate();
        let mut store = InMemoryTrustStore::new();
        let mut machine = SessionStateMachine::new();
        machine.begin_pairing().unwrap();
        assert!(machine.begin_connect(peer.public(), &store).is_err());
        machine.pairing_succeeded(peer.public()).unwrap();
        assert!(machine.can_send_control());
        machine.connection_lost();
        assert_eq!(machine.state(), SessionState::Reconnecting);
        assert!(matches!(
            machine.begin_connect(peer.public(), &store),
            Err(ProtocolError::UntrustedPeer)
        ));
        store
            .add(TrustedPeer {
                public_key: peer.public(),
                name: String::new(),
                endpoint: None,
                paired_at: 1,
            })
            .unwrap();
        machine.begin_connect(peer.public(), &store).unwrap();
        assert_eq!(machine.state(), SessionState::Connecting);
        machine.connected().unwrap();
        assert!(machine.can_send_control());
        machine.forget_peer(&peer.public());
        assert_eq!(machine.state(), SessionState::Disconnected);
        assert!(!machine.can_send_control());
    }
}
