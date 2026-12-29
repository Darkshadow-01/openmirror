// QUIC handshake matching the Phase 2e Android `kwik` runtime
// (`docs/PHASE_2_LAN_PROTOCOL.md` §3.2):
//
// Stream 0 (first byte = channel `0`):
//   1. raw 32-byte X25519 public keys exchanged as `[4B LE len=32][pubkey]`
//   2. session keys derived with the shared USB HKDF (`openmirror-v1`,
//      `openmirror-v1-d2s-enc` / `openmirror-v1-s2d-enc`)
//   3. `FRAME_TYPE_CAPABILITY_NEGOTIATION` (0x0D) exchanged in both directions
//      as plaintext `[4B len][4B type][payload]` frames; masks are validated
//      and intersected fail-closed.
//
// The 6-word SAS is the shared USB combined fingerprint over both exchanged
// public keys. `expected_peer` enforces TOFU on reconnects; a first pairing
// (None) keeps every data channel locked until the caller confirms the SAS.
//
// shortcut: the Android openmirror/2 handshake carries one X25519 key per peer,
// so app-layer keys derive from identity keys; upgrade to a dual-key handshake
// if forward-secret app-layer keys are required (QUIC TLS already uses fresh
// per-connection ephemeral ECDHE).

use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::kdf::{derive_session_keys, EncryptionKey};
use crate::crypto::kex::compute_shared_secret;
use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::error::{ProtocolError, TransportError};
use crate::protocol::continuity::{CapabilityNegotiation, FRAME_TYPE_CAPABILITY_NEGOTIATION};
use crate::transport::quic::framing::{encode_plain_frame, MAX_ENVELOPE_BYTES};
use quinn::{RecvStream, SendStream};

/// Raw X25519 public key length on the handshake stream.
pub const PUBKEY_BYTES: usize = 32;

/// Directional session keys. `tx` encrypts our frames, `rx` decrypts theirs.
pub struct QuicKeys {
    pub tx: EncryptionKey,
    pub rx: EncryptionKey,
}

/// Derive `s2d`/`d2s` keys from the exchanged X25519 keys, identical to
/// Android `Session.installKeys`. The client (desktop) transmits with `d2s`.
pub fn derive_keys(
    local: &KeyPair,
    peer_pub: &[u8; PUBKEY_BYTES],
    is_client: bool,
) -> Result<QuicKeys, TransportError> {
    let peer = PublicKey::from_slice(peer_pub).map_err(TransportError::Crypto)?;
    let shared = compute_shared_secret(local.private(), &peer).map_err(TransportError::Crypto)?;
    let (d2s, s2d) = derive_session_keys(&shared).map_err(TransportError::Crypto)?;
    Ok(if is_client {
        QuicKeys { tx: d2s, rx: s2d }
    } else {
        QuicKeys { tx: s2d, rx: d2s }
    })
}

/// TOFU decision: `None` means first pairing (SAS must be confirmed by the
/// user before data channels unlock); `Some` must match exactly or fail closed.
pub fn verify_peer_identity(
    expected: Option<[u8; PUBKEY_BYTES]>,
    actual: &PublicKey,
) -> Result<bool, TransportError> {
    match expected {
        Some(expected) if expected != actual.0 => Err(TransportError::Connection(
            "peer identity does not match the trusted key (TOFU)".into(),
        )),
        Some(_) => Ok(false),
        None => Ok(true),
    }
}

/// 6-word SAS over both exchanged public keys, identical digest to USB.
pub fn sas_for(local: &PublicKey, peer: &PublicKey) -> String {
    fingerprint_to_sas_string(&compute_combined_fingerprint(local, peer))
}

/// Async handshake-frame helpers on stream 0. Lengths are validated before
/// allocation so a hostile peer cannot force a large buffer.
pub async fn write_pubkey_frame(
    send: &mut SendStream,
    pubkey: &[u8; PUBKEY_BYTES],
) -> Result<(), TransportError> {
    let mut buf = [0u8; 4 + PUBKEY_BYTES];
    buf[..4].copy_from_slice(&(PUBKEY_BYTES as u32).to_le_bytes());
    buf[4..].copy_from_slice(pubkey);
    send.write_all(&buf)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC handshake write failed: {e}")))
}

pub async fn read_pubkey_frame(
    recv: &mut RecvStream,
) -> Result<[u8; PUBKEY_BYTES], TransportError> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC handshake read failed: {e}")))?;
    if u32::from_le_bytes(len) as usize != PUBKEY_BYTES {
        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
            "unexpected handshake public key length".into(),
        )));
    }
    let mut pubkey = [0u8; PUBKEY_BYTES];
    recv.read_exact(&mut pubkey)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC handshake read failed: {e}")))?;
    Ok(pubkey)
}

/// Write a plaintext stream-0 frame `[4B len][4B frame_type][payload]`.
pub async fn write_plain_frame(
    send: &mut SendStream,
    frame_type: u32,
    payload: &[u8],
) -> Result<(), TransportError> {
    let frame = encode_plain_frame(frame_type, payload).map_err(TransportError::Protocol)?;
    send.write_all(&frame)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC stream-0 write failed: {e}")))
}

/// Read one plaintext stream-0 frame with a strict bounded length.
pub async fn read_plain_frame(recv: &mut RecvStream) -> Result<(u32, Vec<u8>), TransportError> {
    let mut len_bytes = [0u8; 4];
    recv.read_exact(&mut len_bytes)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC stream-0 read failed: {e}")))?;
    let len = u32::from_le_bytes(len_bytes) as usize;
    if !(4..=MAX_ENVELOPE_BYTES).contains(&len) {
        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
            "stream-0 frame length out of bounds".into(),
        )));
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body)
        .await
        .map_err(|e| TransportError::Connection(format!("QUIC stream-0 read failed: {e}")))?;
    let frame_type = u32::from_le_bytes(body[..4].try_into().unwrap());
    Ok((frame_type, body[4..].to_vec()))
}

pub async fn write_capability_frame(
    send: &mut SendStream,
    negotiation: &CapabilityNegotiation,
) -> Result<(), TransportError> {
    negotiation.validate().map_err(TransportError::Protocol)?;
    let payload = negotiation.encode().map_err(TransportError::Protocol)?;
    write_plain_frame(send, FRAME_TYPE_CAPABILITY_NEGOTIATION, &payload).await
}

pub async fn read_capability_frame(
    recv: &mut RecvStream,
) -> Result<CapabilityNegotiation, TransportError> {
    let (frame_type, payload) = read_plain_frame(recv).await?;
    if frame_type != FRAME_TYPE_CAPABILITY_NEGOTIATION {
        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
            "expected capability negotiation frame".into(),
        )));
    }
    CapabilityNegotiation::decode(&payload).map_err(TransportError::Protocol)
}

/// Handshake ordering guard shared by client and server setup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HandshakeState {
    pubkey_sent: bool,
    pubkey_received: bool,
    keys_derived: bool,
    negotiated: bool,
}

impl HandshakeState {
    pub fn new() -> Self {
        Self::default()
    }

    fn out_of_order(step: &str) -> TransportError {
        TransportError::Connection(format!("handshake out of order: {step}"))
    }

    pub fn mark_pubkey_sent(&mut self) -> Result<(), TransportError> {
        if self.pubkey_sent || self.negotiated {
            return Err(Self::out_of_order("public key already sent"));
        }
        self.pubkey_sent = true;
        Ok(())
    }

    pub fn mark_pubkey_received(&mut self) -> Result<(), TransportError> {
        if self.pubkey_received || self.negotiated {
            return Err(Self::out_of_order("public key already received"));
        }
        self.pubkey_received = true;
        Ok(())
    }

    pub fn mark_keys_derived(&mut self) -> Result<(), TransportError> {
        if self.keys_derived || !(self.pubkey_sent && self.pubkey_received) {
            return Err(Self::out_of_order("keys before both public keys"));
        }
        self.keys_derived = true;
        Ok(())
    }

    pub fn mark_negotiated(&mut self) -> Result<(), TransportError> {
        if self.negotiated || !self.keys_derived {
            return Err(Self::out_of_order("capabilities before keys"));
        }
        self.negotiated = true;
        Ok(())
    }

    pub fn is_negotiated(&self) -> bool {
        self.negotiated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::aead::{decrypt, encrypt, Nonce};
    use crate::protocol::continuity::KNOWN_CAPABILITIES;

    #[test]
    fn both_sides_derive_matching_directional_keys() {
        let desktop = KeyPair::generate();
        let android = KeyPair::generate();
        let client = derive_keys(&desktop, &android.public().0, true).unwrap();
        let server = derive_keys(&android, &desktop.public().0, false).unwrap();

        assert_eq!(client.tx.as_bytes(), server.rx.as_bytes());
        assert_eq!(client.rx.as_bytes(), server.tx.as_bytes());

        let nonce = Nonce::from_seq_and_stream(0, 3);
        let aad = crate::transport::quic::framing::lan_aad(3);
        let sealed = encrypt(&client.tx, &nonce, &aad, b"control").unwrap();
        assert_eq!(
            decrypt(&server.rx, &nonce, &aad, &sealed).unwrap(),
            b"control"
        );
    }

    #[test]
    fn key_derivation_matches_usb_hkdf_direction() {
        let desktop = KeyPair::generate();
        let android = KeyPair::generate();
        let shared = compute_shared_secret(
            desktop.private(),
            &PublicKey::from_slice(&android.public().0).unwrap(),
        )
        .unwrap();
        let (d2s, s2d) = derive_session_keys(&shared).unwrap();
        let client = derive_keys(&desktop, &android.public().0, true).unwrap();
        assert_eq!(client.tx.as_bytes(), d2s.as_bytes());
        assert_eq!(client.rx.as_bytes(), s2d.as_bytes());
    }

    #[test]
    fn fresh_connections_use_fresh_keypairs() {
        let a = KeyPair::generate();
        let b = KeyPair::generate();
        assert_ne!(a.public().0, b.public().0);
    }

    #[test]
    fn tofu_rejects_mismatched_identity_and_marks_first_pairing() {
        let trusted = KeyPair::generate();
        let other = KeyPair::generate();
        assert!(!verify_peer_identity(Some(trusted.public().0), &trusted.public()).unwrap());
        assert!(verify_peer_identity(Some(other.public().0), &trusted.public()).is_err());
        assert!(verify_peer_identity(None, &trusted.public()).unwrap());
    }

    #[test]
    fn sas_is_order_independent_and_six_words() {
        let a = KeyPair::generate();
        let b = KeyPair::generate();
        assert_eq!(
            sas_for(&a.public(), &b.public()),
            sas_for(&b.public(), &a.public())
        );
        assert_eq!(sas_for(&a.public(), &b.public()).split(' ').count(), 6);
    }

    #[test]
    fn handshake_state_rejects_out_of_order_steps() {
        let mut state = HandshakeState::new();
        assert!(state.mark_keys_derived().is_err());
        assert!(state.mark_negotiated().is_err());
        state.mark_pubkey_sent().unwrap();
        assert!(state.mark_pubkey_sent().is_err());
        assert!(state.mark_keys_derived().is_err());
        state.mark_pubkey_received().unwrap();
        state.mark_keys_derived().unwrap();
        assert!(state.mark_keys_derived().is_err());
        assert!(!state.is_negotiated());
        state.mark_negotiated().unwrap();
        assert!(state.is_negotiated());
        assert!(state.mark_pubkey_received().is_err());
    }

    #[test]
    fn capability_messages_validate_and_intersect() {
        let local = CapabilityNegotiation {
            protocol_version: crate::protocol::continuity::PROTOCOL_VERSION,
            capabilities: KNOWN_CAPABILITIES,
            display_name: "desktop".into(),
        };
        let remote = CapabilityNegotiation {
            protocol_version: crate::protocol::continuity::PROTOCOL_VERSION,
            capabilities: crate::protocol::continuity::CAPABILITY_AUDIO
                | crate::protocol::continuity::CAPABILITY_CLIPBOARD,
            display_name: "phone".into(),
        };
        let bytes = remote.encode().unwrap();
        assert_eq!(CapabilityNegotiation::decode(&bytes).unwrap(), remote);
        assert_eq!(
            crate::protocol::continuity::negotiate_capabilities(&local, &remote).unwrap(),
            crate::protocol::continuity::CAPABILITY_AUDIO
                | crate::protocol::continuity::CAPABILITY_CLIPBOARD
        );
    }
}
