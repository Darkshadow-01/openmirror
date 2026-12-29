use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::error::ProtocolError;
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingMessage,
    PairingPayload, Role, PAIRING_TOKEN_LEN,
};
use openmirror_core::session::{
    decode_session_handshake, encode_session_handshake, EncryptedSession, SessionHandshakeMessage,
    SessionInitiator,
};
use openmirror_core::trust::{Endpoint, FileTrustStore, InMemoryTrustStore};
use openmirror_core::wire::{ControlEvent, Frame, FrameKind, NavAction};
use openmirror_desktop::host::{HostSession, HostStatus, Link};

const NOW: u64 = 1_700_000_000;

#[derive(Default)]
struct LinkState {
    inbound: VecDeque<Frame>,
    outbound: VecDeque<Frame>,
    closed: bool,
}

#[derive(Clone)]
struct FakePeer(Arc<Mutex<LinkState>>);

struct FakeLink(Arc<Mutex<LinkState>>);

impl FakePeer {
    fn pair() -> (Self, FakeLink) {
        let state = Arc::new(Mutex::new(LinkState::default()));
        (Self(state.clone()), FakeLink(state))
    }

    fn send(&self, frame: Frame) {
        self.0.lock().unwrap().inbound.push_back(frame);
    }

    fn recv(&self) -> Option<Frame> {
        self.0.lock().unwrap().outbound.pop_front()
    }

    fn disconnect(&self) {
        self.0.lock().unwrap().closed = true;
    }
}

impl Link for FakeLink {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err(ProtocolError::Io("link closed".into()));
        }
        state.outbound.push_back(frame.clone());
        Ok(())
    }

    fn recv_frame(&mut self, _timeout: Duration) -> Result<Option<Frame>, ProtocolError> {
        let mut state = self.0.lock().unwrap();
        if let Some(frame) = state.inbound.pop_front() {
            return Ok(Some(frame));
        }
        if state.closed {
            return Err(ProtocolError::Io("peer closed link".into()));
        }
        Ok(None)
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "openmirror-desktop-{label}-{}-{nanos}",
        std::process::id()
    ))
}

fn endpoint() -> Endpoint {
    Endpoint {
        address: "127.0.0.1".into(),
        port: 47654,
    }
}

fn session_with_memory(now: u64) -> (HostSession, KeyPair) {
    let identity = KeyPair::generate();
    let session = HostSession::new(
        identity.clone(),
        Box::new(InMemoryTrustStore::new()),
        endpoint(),
        now,
    )
    .unwrap();
    (session, identity)
}

fn pairing_frame(message: &PairingMessage) -> Frame {
    Frame {
        kind: FrameKind::Pairing,
        payload: encode_pairing_message(message).unwrap(),
    }
}

fn handshake_frame(message: &SessionHandshakeMessage) -> Frame {
    Frame {
        kind: FrameKind::Handshake,
        payload: encode_session_handshake(message).unwrap(),
    }
}

fn decode_pairing(frame: &Frame) -> PairingMessage {
    assert_eq!(frame.kind, FrameKind::Pairing);
    decode_pairing_message(&frame.payload).unwrap()
}

fn decode_handshake(frame: &Frame) -> SessionHandshakeMessage {
    assert_eq!(frame.kind, FrameKind::Handshake);
    decode_session_handshake(&frame.payload).unwrap()
}

fn start_pairing(
    session: &mut HostSession,
    peer: &FakePeer,
    companion_id: &KeyPair,
    now: u64,
) -> PairingCompanion {
    let payload = session.qr_payload().clone();
    let mut companion = PairingCompanion::new(companion_id.clone(), payload, now).unwrap();
    peer.send(pairing_frame(&PairingMessage::Hello(companion.hello())));
    session.poll(now, Duration::ZERO);
    let response = decode_pairing(&peer.recv().expect("host pairing response"));
    let PairingMessage::Response(response) = response else {
        panic!("expected pairing response");
    };
    companion.handle_response(&response).unwrap();
    companion
}

fn finish_pairing(
    session: &mut HostSession,
    peer: &FakePeer,
    companion: &mut PairingCompanion,
    now: u64,
) {
    let companion_confirm = companion.confirm_sas().unwrap();
    peer.send(pairing_frame(&PairingMessage::Confirm(companion_confirm)));
    session.poll(now, Duration::ZERO);
    session.confirm_sas(now).unwrap();
    let host_confirm = decode_pairing(&peer.recv().expect("host confirm after pairing"));
    let PairingMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected host confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(companion.is_complete());
}

fn pair_host(
    session: &mut HostSession,
    peer: &FakePeer,
    companion_id: &KeyPair,
    now: u64,
) -> (PairingCompanion, EncryptedSession) {
    let mut companion = start_pairing(session, peer, companion_id, now);
    finish_pairing(session, peer, &mut companion, now);
    let keys = companion.session_keys().unwrap();
    (companion, EncryptedSession::new(keys, Role::Companion))
}

fn run_session_handshake(
    session: &mut HostSession,
    peer: &FakePeer,
    companion_id: &KeyPair,
    host_pub: PublicKey,
    now: u64,
    check_connecting: bool,
) -> EncryptedSession {
    let mut initiator = SessionInitiator::new(companion_id.clone(), Role::Companion, host_pub);
    peer.send(handshake_frame(&SessionHandshakeMessage::Hello(
        initiator.hello(),
    )));
    session.poll(now, Duration::ZERO);
    if check_connecting {
        assert_eq!(session.snapshot().status, HostStatus::Connecting);
    }
    let response = decode_handshake(&peer.recv().expect("session response"));
    let SessionHandshakeMessage::Response(response) = response else {
        panic!("expected session response");
    };
    initiator.handle_response(&response).unwrap();

    let initiator_confirm = initiator.confirm().unwrap();
    let host_confirm = decode_handshake(&peer.recv().expect("host session confirm"));
    let SessionHandshakeMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected host session confirm");
    };
    initiator.handle_confirm(&host_confirm).unwrap();
    assert!(initiator.is_complete());

    peer.send(handshake_frame(&SessionHandshakeMessage::Confirm(
        initiator_confirm,
    )));
    session.poll(now, Duration::ZERO);
    let keys = initiator.session_keys().unwrap();
    EncryptedSession::new(keys, Role::Companion)
}

#[test]
fn disconnected_host_shows_real_qr_payload_and_rotates_on_expiry_or_refresh() {
    let (mut session, identity) = session_with_memory(NOW);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert_eq!(snapshot.error, None);
    assert!(!snapshot.can_send_control);
    let qr_json = snapshot.qr_json.expect("disconnected host must show QR");
    let payload = PairingPayload::decode(&qr_json).unwrap();
    assert_eq!(payload.host_public_key, identity.public());
    assert_eq!(payload.endpoint(), endpoint());
    assert_eq!(payload.expires_at, NOW + 120);
    assert_eq!(snapshot.qr_expires_at, Some(payload.expires_at));
    assert_eq!(session.qr_payload(), &payload);

    // Expiry rotates the payload, never reusing the token.
    session.tick(payload.expires_at);
    let rotated = session.snapshot();
    assert_eq!(rotated.status, HostStatus::Disconnected);
    let rotated_payload = PairingPayload::decode(&rotated.qr_json.unwrap()).unwrap();
    assert_ne!(rotated_payload.token, payload.token);
    assert_eq!(rotated_payload.expires_at, payload.expires_at + 120);

    // Explicit refresh is the manual retry path.
    session.refresh_qr(payload.expires_at + 5).unwrap();
    let refreshed = session.qr_payload().clone();
    assert_ne!(refreshed.token, rotated_payload.token);
    assert_eq!(refreshed.expires_at, payload.expires_at + 125);
}

#[test]
fn pairing_shows_matching_sas_and_pins_trust_only_after_both_confirm() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    let snapshot = session.snapshot();
    let HostStatus::PairingSas {
        sas_digits,
        sas_words,
        host_confirmed,
    } = snapshot.status
    else {
        panic!("expected pairing SAS status, got {:?}", snapshot.status);
    };
    assert_eq!(sas_digits, companion.sas_digits().unwrap());
    assert_eq!(sas_digits.len(), 6);
    assert!(sas_digits.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(sas_words, companion.sas().unwrap());
    assert!(!host_confirmed);
    assert!(session.trusted_peers().is_empty());
    assert!(!session.can_send_control());
    assert!(session.snapshot().qr_json.is_none());

    // Companion confirms first: Host still pins nothing until its own user confirms.
    let companion_confirm = companion.confirm_sas().unwrap();
    peer.send(pairing_frame(&PairingMessage::Confirm(companion_confirm)));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.trusted_peers().is_empty());
    assert!(matches!(
        session.snapshot().status,
        HostStatus::PairingSas {
            host_confirmed: false,
            ..
        }
    ));

    // Explicit Host confirm completes the pairing and pins the peer.
    session.confirm_sas(NOW + 3).unwrap();
    let host_confirm = decode_pairing(&peer.recv().expect("host confirm"));
    let PairingMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(companion.is_complete());
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.can_send_control());
    let peers = session.trusted_peers();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].public_key, companion_id.public());
    assert_eq!(peers[0].paired_at, NOW + 1);
}

#[test]
fn host_confirm_alone_does_not_pin_trust_before_peer_confirms() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);

    session.confirm_sas(NOW + 2).unwrap();
    assert!(matches!(
        session.snapshot().status,
        HostStatus::PairingSas {
            host_confirmed: true,
            ..
        }
    ));
    assert!(session.trusted_peers().is_empty());
    assert!(session
        .send_control(ControlEvent::Nav(NavAction::Home), NOW + 2)
        .is_err());
    let host_confirm = decode_pairing(&peer.recv().expect("host confirm"));
    let PairingMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();

    // Peer confirm arrives later and completes pairing.
    let companion_confirm = companion.confirm_sas().unwrap();
    peer.send(pairing_frame(&PairingMessage::Confirm(companion_confirm)));
    session.poll(NOW + 3, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);
}

#[test]
fn failed_tampered_and_expired_pairings_store_no_trust() {
    // Wrong token / unknown QR.
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let wrong_payload = PairingPayload::with_token(
        "127.0.0.1",
        47654,
        identity.public(),
        [0xAA; PAIRING_TOKEN_LEN],
        NOW,
        120,
    )
    .unwrap();
    let wrong = PairingCompanion::new(companion_id.clone(), wrong_payload, NOW).unwrap();
    peer.send(pairing_frame(&PairingMessage::Hello(wrong.hello())));
    session.poll(NOW + 1, Duration::ZERO);
    assert!(session.trusted_peers().is_empty());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.snapshot().error.is_some());

    // Tampered confirm MAC fails and stores nothing.
    let (mut session, _identity) = session_with_memory(NOW);
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    let mut confirm = companion.confirm_sas().unwrap();
    confirm.confirm_mac[0] ^= 0x80;
    peer.send(pairing_frame(&PairingMessage::Confirm(confirm)));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.trusted_peers().is_empty());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.snapshot().error.is_some());
    assert!(session.snapshot().qr_json.is_some());

    // Expired pairings also fail closed and expose a fresh QR for retry.
    let (mut session, _identity) = session_with_memory(NOW);
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let _companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    let expired_at = NOW + 200;
    session.tick(expired_at);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot.error.is_some());
    assert!(session.trusted_peers().is_empty());
    let fresh = PairingPayload::decode(&snapshot.qr_json.unwrap()).unwrap();
    assert!(!fresh.is_expired(expired_at));
}

#[test]
fn trusted_phone_persists_and_reconnects_without_qr_while_untrusted_is_rejected() {
    let dir = temp_dir("reconnect");
    let trust_path = dir.join("trust.json");
    let host_identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let host_pub = host_identity.public();

    // First run: pair through QR and persist trust.
    {
        let store = FileTrustStore::open(&trust_path).unwrap();
        let mut session =
            HostSession::new(host_identity.clone(), Box::new(store), endpoint(), NOW).unwrap();
        let (peer, link) = FakePeer::pair();
        session.attach_link(Box::new(link));
        let _ = pair_host(&mut session, &peer, &companion_id, NOW + 1);
        assert_eq!(session.trusted_peers().len(), 1);
    }

    // Restart: trust survives and reconnect needs no new QR/token.
    let store = FileTrustStore::open(&trust_path).unwrap();
    let mut session = HostSession::new(
        host_identity.clone(),
        Box::new(store),
        endpoint(),
        NOW + 100,
    )
    .unwrap();
    assert_eq!(session.trusted_peers().len(), 1);
    assert_eq!(session.trusted_peers()[0].public_key, companion_id.public());
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let mut peer_session = run_session_handshake(
        &mut session,
        &peer,
        &companion_id,
        host_pub,
        NOW + 101,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.trusted_peers().len() == 1);
    let qr_json = session.snapshot().qr_json;
    assert!(qr_json.is_none());

    // Encrypted round trip with the resumed session.
    let ping = Frame {
        kind: FrameKind::Video,
        payload: vec![0x11, 0x22, 0x33],
    };
    let sealed = peer_session.seal(&ping).unwrap();
    peer.send(sealed);
    session.poll(NOW + 102, Duration::ZERO);
    assert_eq!(session.last_frame(), Some(&ping.payload[..]));

    // Unknown phone is rejected and adds no trust.
    let stranger = KeyPair::generate();
    let (stranger_peer, stranger_link) = FakePeer::pair();
    // Force a fresh host to test rejection without disturbing the connected link.
    let (mut fresh, fresh_identity) = session_with_memory(NOW);
    let _ = fresh_identity;
    fresh.attach_link(Box::new(stranger_link));
    let outsider = SessionInitiator::new(
        stranger,
        Role::Companion,
        fresh.qr_payload().host_public_key,
    );
    stranger_peer.send(handshake_frame(&SessionHandshakeMessage::Hello(
        outsider.hello(),
    )));
    fresh.poll(NOW + 1, Duration::ZERO);
    assert!(fresh.trusted_peers().is_empty());
    assert_eq!(fresh.snapshot().status, HostStatus::Disconnected);
    assert!(fresh.snapshot().error.is_some());
    assert!(stranger_peer.recv().is_none());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn drop_clears_frame_shows_reconnecting_and_gates_control_until_trusted_reconnect() {
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut companion_session) =
        pair_host(&mut session, &peer, &companion_id, NOW + 1);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.can_send_control());

    // Live video frame is held and control is accepted while connected.
    let video = Frame {
        kind: FrameKind::Video,
        payload: vec![1, 2, 3, 4, 5, 6, 7, 8],
    };
    peer.send(companion_session.seal(&video).unwrap());
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.last_frame(), Some(&video.payload[..]));

    session
        .send_control(ControlEvent::Nav(NavAction::Back), NOW + 2)
        .unwrap();
    let control_frame = peer.recv().expect("encrypted control frame");
    assert_eq!(control_frame.kind, FrameKind::Control);
    let opened = companion_session.open(&control_frame).unwrap();
    assert_eq!(
        openmirror_core::wire::decode_control(&opened.payload).unwrap(),
        ControlEvent::Nav(NavAction::Back)
    );

    // Drop: stale frame disappears immediately, state is reconnecting, control gated.
    peer.disconnect();
    session.poll(NOW + 3, Duration::ZERO);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Reconnecting);
    assert_eq!(snapshot.peer_name.as_deref(), Some("Android phone"));
    assert!(snapshot.error.is_some());
    assert_eq!(session.last_frame(), None);
    assert!(!session.can_send_control());
    assert!(session
        .send_control(ControlEvent::Nav(NavAction::Home), NOW + 3)
        .is_err());
    assert!(session.trusted_peers().len() == 1);

    // A fresh fake link reconnects using pinned Trust (no QR) and traverses Connecting.
    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let _peer_session2 = run_session_handshake(
        &mut session,
        &peer2,
        &companion_id,
        identity.public(),
        NOW + 4,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.last_frame(), None);
    assert!(session.can_send_control());
}
