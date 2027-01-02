use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openmirror_core::crypto::keypair::{KeyPair, PublicKey};
use openmirror_core::error::ProtocolError;
use openmirror_core::notification::{encode_notification, NotificationPayload};
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingMessage,
    PairingPayload, Role, PAIRING_TOKEN_LEN,
};
use openmirror_core::session::{
    decode_session_handshake, encode_session_handshake, EncryptedSession, SessionHandshakeMessage,
    SessionInitiator,
};
use openmirror_core::trust::{
    Endpoint, FileTrustStore, InMemoryTrustStore, TrustStore, TrustedPeer,
};
use openmirror_core::video::{
    decode_video_capability, decode_video_feedback, encode_video_packet, VideoPacket,
    VideoPacketType,
};
use openmirror_core::wire::{
    decode_control, encode_control, encode_frame, ControlEvent, Frame, FrameKind, NavAction,
};
use openmirror_desktop::host::{
    HostSession, HostStatus, Link, LinkKind, MAX_NOTIFICATION_BANNERS,
    NOTIFICATION_BANNER_DURATION_MS,
};
use rusty_h264::{Encoder, EncoderConfig, YuvFrame};

const NOW: u64 = 1_700_000_000;

#[derive(Default)]
struct LinkState {
    inbound: VecDeque<Frame>,
    outbound: VecDeque<Frame>,
    closed: bool,
    fail_capability_send: bool,
    dropped: bool,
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

    fn fail_capability_send(&self) {
        self.0.lock().unwrap().fail_capability_send = true;
    }

    fn is_dropped(&self) -> bool {
        self.0.lock().unwrap().dropped
    }
}

impl Drop for FakeLink {
    fn drop(&mut self) {
        self.0.lock().unwrap().dropped = true;
    }
}

impl Link for FakeLink {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Err(ProtocolError::Io("link closed".into()));
        }
        if state.fail_capability_send && frame.kind == FrameKind::Capability {
            return Err(ProtocolError::Io("capability write failed".into()));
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

#[derive(Clone, Default)]
struct WireRecord(Arc<Mutex<Vec<Vec<u8>>>>);

impl WireRecord {
    fn record(&self, frame: &Frame) {
        self.0.lock().unwrap().push(encode_frame(frame).unwrap());
    }

    fn contains(&self, needle: &[u8]) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
    }

    fn frames(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// Records the encoded wire bytes of every frame crossing a Host Link in either direction.
struct RecordingLink {
    inner: FakeLink,
    record: WireRecord,
}

impl Link for RecordingLink {
    fn send_frame(&mut self, frame: &Frame) -> Result<(), ProtocolError> {
        self.inner.send_frame(frame)?;
        self.record.record(frame);
        Ok(())
    }

    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Frame>, ProtocolError> {
        let frame = self.inner.recv_frame(timeout)?;
        if let Some(frame) = &frame {
            self.record.record(frame);
        }
        Ok(frame)
    }
}

struct FailingAddTrustStore {
    inner: InMemoryTrustStore,
}

impl TrustStore for FailingAddTrustStore {
    fn add(&mut self, _peer: TrustedPeer) -> Result<(), ProtocolError> {
        Err(ProtocolError::Io("trust store write failed".into()))
    }

    fn get(&self, public_key: &PublicKey) -> Option<TrustedPeer> {
        self.inner.get(public_key)
    }

    fn list(&self) -> Vec<TrustedPeer> {
        self.inner.list()
    }

    fn remove(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError> {
        self.inner.remove(public_key)
    }
}

struct FailingRemoveTrustStore {
    inner: InMemoryTrustStore,
}

impl TrustStore for FailingRemoveTrustStore {
    fn add(&mut self, peer: TrustedPeer) -> Result<(), ProtocolError> {
        self.inner.add(peer)
    }

    fn get(&self, public_key: &PublicKey) -> Option<TrustedPeer> {
        self.inner.get(public_key)
    }

    fn list(&self) -> Vec<TrustedPeer> {
        self.inner.list()
    }

    fn remove(&mut self, _public_key: &PublicKey) -> Result<bool, ProtocolError> {
        Err(ProtocolError::Io("trust store remove failed".into()))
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

fn expect_capability(peer: &FakePeer, session: &mut EncryptedSession) {
    let sealed = peer.recv().expect("host video capability");
    assert_eq!(sealed.kind, FrameKind::Capability);
    let opened = session.open(&sealed).unwrap();
    let capability = decode_video_capability(&opened.payload).unwrap();
    assert!(capability.supports_h264());
    assert_eq!(capability.profiles, vec!["baseline", "main"]);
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
    let mut encrypted = EncryptedSession::new(keys, Role::Companion);
    expect_capability(peer, &mut encrypted);
    (companion, encrypted)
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
    let mut encrypted = EncryptedSession::new(keys, Role::Companion);
    expect_capability(peer, &mut encrypted);
    encrypted
}

fn split_nals(stream: &[u8]) -> Vec<Vec<u8>> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            let start = if i > 0 && stream[i - 1] == 0 {
                i - 1
            } else {
                i
            };
            starts.push((start, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .filter_map(|(idx, &(_start, body))| {
            let end = starts.get(idx + 1).map_or(stream.len(), |next| next.0);
            (body < end).then(|| {
                let mut nal = vec![0, 0, 0, 1];
                nal.extend_from_slice(&stream[body..end]);
                nal
            })
        })
        .collect()
}

/// Encodes tiny all-intra 64x64 H.264 keyframes, returning config (SPS/PPS) and frame AUs.
fn h264_config_and_frames(count: usize) -> (Vec<u8>, Vec<Vec<u8>>) {
    let mut config = EncoderConfig::new(64, 64);
    config.lookahead = 0;
    config.scenecut = 0;
    config.gop_size = 1;
    let mut encoder = Encoder::new(config).unwrap();
    let mut config_bytes = Vec::new();
    let mut frames = Vec::new();
    for _ in 0..count {
        let bitstream = encoder.encode(&YuvFrame::black(64, 64));
        let mut frame_bytes = Vec::new();
        for nal in split_nals(&bitstream) {
            match nal[4] & 0x1f {
                7 | 8 => config_bytes.extend_from_slice(&nal),
                5 | 1 => frame_bytes.extend_from_slice(&nal),
                _ => {}
            }
        }
        if !frame_bytes.is_empty() {
            frames.push(frame_bytes);
        }
    }
    (config_bytes, frames)
}

fn video_config_packet(data: Vec<u8>) -> VideoPacket {
    VideoPacket {
        packet_type: VideoPacketType::Config,
        keyframe: false,
        rotation_quarter_turns: 0,
        width: 64,
        height: 64,
        sequence: 0,
        timestamp_us: 0,
        data,
    }
}

fn video_frame_packet(sequence: u32, data: Vec<u8>) -> VideoPacket {
    VideoPacket {
        packet_type: VideoPacketType::Frame,
        keyframe: true,
        rotation_quarter_turns: 0,
        width: 64,
        height: 64,
        sequence,
        timestamp_us: u64::from(sequence) * 16_666,
        data,
    }
}

fn sealed_video(session: &mut EncryptedSession, packet: &VideoPacket) -> Frame {
    let frame = Frame {
        kind: FrameKind::Video,
        payload: encode_video_packet(packet).unwrap(),
    };
    session.seal(&frame).unwrap()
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
fn pairing_expiry_between_hello_and_confirm_rejects_and_pins_no_trust() {
    // Peer confirm arrives at expiry: the host drops the pairing offer and pins nothing.
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    let expires_at = session.qr_payload().expires_at;
    peer.send(pairing_frame(&PairingMessage::Confirm(
        companion.confirm_sas().unwrap(),
    )));
    session.poll(expires_at, Duration::ZERO);
    assert!(peer.is_dropped());
    assert!(session.trusted_peers().is_empty());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|error| error.contains("expired")));
    let fresh = PairingPayload::decode(&snapshot.qr_json.expect("fresh QR after expiry")).unwrap();
    assert!(!fresh.is_expired(expires_at));

    // Host-side SAS confirm after expiry fails honestly and pins nothing.
    let (mut session, _identity) = session_with_memory(NOW);
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let _companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    let expires_at = session.qr_payload().expires_at;
    assert!(matches!(
        session.confirm_sas(expires_at),
        Err(ProtocolError::PairingExpired)
    ));
    assert!(peer.is_dropped());
    assert!(session.trusted_peers().is_empty());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|error| error.contains("expired")));
    let fresh = PairingPayload::decode(&snapshot.qr_json.expect("fresh QR after expiry")).unwrap();
    assert!(!fresh.is_expired(expires_at));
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

    // Encrypted config + keyframe round trip with the resumed session.
    let (config_bytes, frames) = h264_config_and_frames(1);
    let config = sealed_video(&mut peer_session, &video_config_packet(config_bytes));
    peer.send(config);
    session.poll(NOW + 102, Duration::ZERO);
    assert!(session.video_frame().is_none());
    let frame = sealed_video(&mut peer_session, &video_frame_packet(1, frames[0].clone()));
    peer.send(frame);
    session.poll(NOW + 102, Duration::ZERO);
    let decoded = session.video_frame().expect("decoded video frame");
    assert_eq!(decoded.sequence, 1);
    assert_eq!((decoded.width, decoded.height), (64, 64));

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
fn companion_device_name_labels_peer_and_reconnect_updates_it() {
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let payload = session.qr_payload().clone();
    let mut companion = PairingCompanion::new(companion_id.clone(), payload, NOW + 1)
        .unwrap()
        .with_device_name("Pixel 9");
    let hello = companion.hello();
    peer.send(pairing_frame(&PairingMessage::Hello(hello)));
    session.poll(NOW + 1, Duration::ZERO);
    let PairingMessage::Response(response) = decode_pairing(&peer.recv().unwrap()) else {
        panic!("expected pairing response");
    };
    companion.handle_response(&response).unwrap();
    finish_pairing(&mut session, &peer, &mut companion, NOW + 2);
    assert_eq!(session.snapshot().peer_name.as_deref(), Some("Pixel 9"));
    assert_eq!(session.trusted_peers()[0].name, "Pixel 9");

    peer.disconnect();
    session.poll(NOW + 3, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);

    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let mut initiator =
        SessionInitiator::new(companion_id.clone(), Role::Companion, identity.public())
            .with_device_name("Pixel 9 Pro");
    let hello = initiator.hello();
    peer2.send(handshake_frame(&SessionHandshakeMessage::Hello(hello)));
    session.poll(NOW + 4, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connecting);
    assert_eq!(session.snapshot().peer_name.as_deref(), Some("Pixel 9"));
    assert_eq!(session.trusted_peers()[0].name, "Pixel 9");
    let SessionHandshakeMessage::Response(response) = decode_handshake(&peer2.recv().unwrap())
    else {
        panic!("expected session response");
    };
    initiator.handle_response(&response).unwrap();
    let initiator_confirm = initiator.confirm().unwrap();
    let SessionHandshakeMessage::Confirm(host_confirm) = decode_handshake(&peer2.recv().unwrap())
    else {
        panic!("expected host session confirm");
    };
    initiator.handle_confirm(&host_confirm).unwrap();
    peer2.send(handshake_frame(&SessionHandshakeMessage::Confirm(
        initiator_confirm,
    )));
    session.poll(NOW + 5, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.snapshot().peer_name.as_deref(), Some("Pixel 9 Pro"));
    assert_eq!(session.trusted_peers()[0].name, "Pixel 9 Pro");
}

#[test]
fn tampered_session_hello_name_is_rejected_and_keeps_persisted_trust_name() {
    let identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let original = TrustedPeer {
        public_key: companion_id.public(),
        name: "Original Phone".into(),
        endpoint: None,
        paired_at: NOW,
    };
    let mut store = InMemoryTrustStore::new();
    store.add(original.clone()).unwrap();
    let mut session = HostSession::new(identity.clone(), Box::new(store), endpoint(), NOW).unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let mut initiator =
        SessionInitiator::new(companion_id.clone(), Role::Companion, identity.public());
    let mut hello = initiator.hello();
    hello.device_name = Some("Spoofed Phone".into());
    peer.send(handshake_frame(&SessionHandshakeMessage::Hello(hello)));
    session.poll(NOW + 1, Duration::ZERO);

    assert_eq!(session.snapshot().status, HostStatus::Connecting);
    assert_eq!(
        session.snapshot().peer_name.as_deref(),
        Some("Original Phone")
    );
    assert_eq!(session.trusted_peers(), vec![original.clone()]);

    let SessionHandshakeMessage::Response(response) = decode_handshake(&peer.recv().unwrap())
    else {
        panic!("expected session response");
    };
    initiator.handle_response(&response).unwrap();
    let confirm = initiator.confirm().unwrap();
    let SessionHandshakeMessage::Confirm(host_confirm) = decode_handshake(&peer.recv().unwrap())
    else {
        panic!("expected host session confirm");
    };
    assert!(initiator.handle_confirm(&host_confirm).is_err());
    peer.send(handshake_frame(&SessionHandshakeMessage::Confirm(confirm)));
    session.poll(NOW + 2, Duration::ZERO);

    assert_ne!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(
        session.snapshot().peer_name.as_deref(),
        Some("Original Phone")
    );
    assert_eq!(session.trusted_peers(), vec![original]);
    assert!(session
        .snapshot()
        .error
        .as_deref()
        .is_some_and(|err| err.contains("key confirmation")));
    assert!(peer.is_dropped());
    assert!(peer.recv().is_none());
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

    // Live video config + a contiguous frame burst decode in reference order.
    let (config_bytes, frames) = h264_config_and_frames(2);
    peer.send(sealed_video(
        &mut companion_session,
        &video_config_packet(config_bytes),
    ));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.video_frame().is_none());
    let frame1 = sealed_video(
        &mut companion_session,
        &video_frame_packet(1, frames[0].clone()),
    );
    let frame2 = sealed_video(
        &mut companion_session,
        &video_frame_packet(2, frames[1].clone()),
    );
    peer.send(frame1);
    peer.send(frame2);
    session.poll(NOW + 2, Duration::ZERO);
    let decoded = session.video_frame().expect("ordered frame decoded");
    assert_eq!(decoded.sequence, 2);
    assert_eq!((decoded.width, decoded.height), (64, 64));
    assert_eq!(session.video_decode_errors(), 0);
    assert!(
        peer.recv().is_none(),
        "ordered decode drops nothing on a contiguous burst"
    );

    // A malformed video packet is counted, clears stale state, and requests a keyframe.
    let malformed = companion_session
        .seal(&Frame {
            kind: FrameKind::Video,
            payload: vec![0xFF; 8],
        })
        .unwrap();
    peer.send(malformed);
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.video_decode_errors(), 1);
    assert!(session.video_frame().is_none());
    let error_feedback_frame = peer.recv().expect("feedback after decode error");
    assert_eq!(error_feedback_frame.kind, FrameKind::VideoFeedback);
    let error_feedback = decode_video_feedback(
        &companion_session
            .open(&error_feedback_frame)
            .unwrap()
            .payload,
    )
    .unwrap();
    assert!(error_feedback.pressure);
    assert_eq!(error_feedback.dropped_frames, 0);
    assert_eq!(error_feedback.decode_errors, 1);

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
    assert!(session.video_frame().is_none());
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
    assert!(session.video_frame().is_none());
    assert!(session.can_send_control());
}

#[test]
fn rotation_change_clears_stale_frame_and_healthy_feedback_recovers_periodically() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut companion_session) =
        pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let (config_bytes, frames) = h264_config_and_frames(2);

    let config = video_config_packet(config_bytes.clone());
    peer.send(sealed_video(&mut companion_session, &config));
    peer.send(sealed_video(
        &mut companion_session,
        &video_frame_packet(1, frames[0].clone()),
    ));
    session.poll(NOW + 2, Duration::ZERO);
    let portrait = session.video_frame().expect("initial portrait frame");
    assert_eq!(portrait.rotation_quarter_turns, 0);
    assert!(
        peer.recv().is_none(),
        "no feedback on first healthy video poll"
    );

    // Portrait -> landscape config: stale frame disappears and a keyframe is requested.
    let mut rotated_config = config;
    rotated_config.rotation_quarter_turns = 1;
    peer.send(sealed_video(&mut companion_session, &rotated_config));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.video_frame().is_none());
    let request_frame = peer
        .recv()
        .expect("feedback requesting keyframe after rotation");
    assert_eq!(request_frame.kind, FrameKind::VideoFeedback);
    let request =
        decode_video_feedback(&companion_session.open(&request_frame).unwrap().payload).unwrap();
    assert!(request.pressure);
    assert_eq!(request.dropped_frames, 0);
    assert_eq!(request.decode_errors, 0);

    let mut rotated_frame = video_frame_packet(2, frames[1].clone());
    rotated_frame.rotation_quarter_turns = 1;
    peer.send(sealed_video(&mut companion_session, &rotated_frame));
    session.poll(NOW + 2, Duration::ZERO);
    let landscape = session.video_frame().expect("rotated frame decoded");
    assert_eq!(landscape.sequence, 2);
    assert_eq!(landscape.rotation_quarter_turns, 1);
    assert_eq!((landscape.width, landscape.height), (64, 64));
    assert!(peer.recv().is_none());

    // One second later with no drops, the Host emits a healthy periodic feedback frame.
    session.poll(NOW + 3, Duration::ZERO);
    let feedback_frame = peer.recv().expect("periodic healthy feedback");
    assert_eq!(feedback_frame.kind, FrameKind::VideoFeedback);
    let feedback =
        decode_video_feedback(&companion_session.open(&feedback_frame).unwrap().payload).unwrap();
    assert!(!feedback.pressure);
    assert_eq!(feedback.dropped_frames, 0);
    assert_eq!(feedback.decode_errors, 0);
    session.poll(NOW + 3, Duration::ZERO);
    assert!(
        peer.recv().is_none(),
        "feedback is rate limited to once per second"
    );
}

#[test]
fn video_loss_clears_stale_frame_requests_keyframe_and_recovers_on_idr() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut companion_session) =
        pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let (config_bytes, frames) = h264_config_and_frames(2);

    peer.send(sealed_video(
        &mut companion_session,
        &video_config_packet(config_bytes),
    ));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.video_frame().is_none());
    assert!(
        peer.recv().is_none(),
        "initial config does not request a keyframe"
    );

    peer.send(sealed_video(
        &mut companion_session,
        &video_frame_packet(1, frames[0].clone()),
    ));
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.video_frame().unwrap().sequence, 1);
    assert!(peer.recv().is_none());

    // Sequence 2 is lost; delta 3 clears the stale frame and requests a fresh keyframe.
    let mut lost_delta = video_frame_packet(3, frames[0].clone());
    lost_delta.keyframe = false;
    peer.send(sealed_video(&mut companion_session, &lost_delta));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.video_frame().is_none());
    let feedback_frame = peer
        .recv()
        .expect("feedback requesting keyframe after loss");
    assert_eq!(feedback_frame.kind, FrameKind::VideoFeedback);
    let feedback =
        decode_video_feedback(&companion_session.open(&feedback_frame).unwrap().payload).unwrap();
    assert!(feedback.pressure);
    assert!(feedback.dropped_frames >= 1);
    assert_eq!(feedback.decode_errors, 0);

    // A later delta stays gated and never replaces the cleared frame.
    let mut gated_delta = video_frame_packet(4, frames[0].clone());
    gated_delta.keyframe = false;
    peer.send(sealed_video(&mut companion_session, &gated_delta));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.video_frame().is_none());
    while let Some(frame) = peer.recv() {
        assert_eq!(frame.kind, FrameKind::VideoFeedback);
        let feedback =
            decode_video_feedback(&companion_session.open(&frame).unwrap().payload).unwrap();
        assert!(feedback.pressure);
    }

    // Only a fresh IDR keyframe restores the Mirror View.
    peer.send(sealed_video(
        &mut companion_session,
        &video_frame_packet(5, frames[1].clone()),
    ));
    session.poll(NOW + 2, Duration::ZERO);
    let recovered = session.video_frame().expect("fresh keyframe recovers");
    assert_eq!(recovered.sequence, 5);
    assert_eq!((recovered.width, recovered.height), (64, 64));
}

#[test]
fn connected_host_round_trips_all_control_events_and_gates_non_connected_states() {
    use openmirror_core::wire::{
        ControlEvent, KeyAction, KeyEvent, ScrollEvent, TouchAction, TouchEvent,
    };

    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    // Untrusted/disconnected state rejects control before pairing.
    assert!(session.send_control(ControlEvent::VolumeUp, NOW).is_err());

    let (_companion, mut companion_session) =
        pair_host(&mut session, &peer, &companion_id, NOW + 1);

    let events = vec![
        ControlEvent::Touch(TouchEvent {
            pointer_id: 0,
            action: TouchAction::Down,
            x: 0.25,
            y: 0.5,
        }),
        ControlEvent::Touch(TouchEvent {
            pointer_id: 0,
            action: TouchAction::Move,
            x: 0.3,
            y: 0.55,
        }),
        ControlEvent::Touch(TouchEvent {
            pointer_id: 0,
            action: TouchAction::Up,
            x: 0.3,
            y: 0.55,
        }),
        ControlEvent::Scroll(ScrollEvent {
            x: 0.5,
            y: 0.5,
            dx: 0.0,
            dy: 0.25,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 29,
            action: KeyAction::Down,
            character: Some('a'),
            modifiers: 0,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 29,
            action: KeyAction::Up,
            character: Some('a'),
            modifiers: 0,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 66,
            action: KeyAction::Down,
            character: None,
            modifiers: 0,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 29,
            action: KeyAction::Down,
            character: None,
            modifiers: 2,
        }),
        ControlEvent::Nav(NavAction::Notifications),
        ControlEvent::Nav(NavAction::QuickSettings),
        ControlEvent::Rotate(90),
        ControlEvent::VolumeUp,
        ControlEvent::VolumeDown,
    ];
    for event in &events {
        session.send_control(event.clone(), NOW + 2).unwrap();
        let sealed = peer.recv().expect("encrypted control frame");
        assert_eq!(sealed.kind, FrameKind::Control);
        let opened = companion_session.open(&sealed).unwrap();
        assert_eq!(
            openmirror_core::wire::decode_control(&opened.payload).unwrap(),
            *event
        );
    }

    // Pairing/Connecting/Reconnecting gate control: drop link and verify rejection.
    peer.disconnect();
    session.poll(NOW + 3, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(!session.can_send_control());
    for event in [
        ControlEvent::Touch(TouchEvent {
            pointer_id: 0,
            action: TouchAction::Down,
            x: 0.5,
            y: 0.5,
        }),
        ControlEvent::Scroll(ScrollEvent {
            x: 0.5,
            y: 0.5,
            dx: 0.0,
            dy: 0.1,
        }),
        ControlEvent::Key(KeyEvent {
            keycode: 66,
            action: KeyAction::Down,
            character: None,
            modifiers: 0,
        }),
        ControlEvent::Nav(NavAction::Back),
        ControlEvent::Rotate(90),
        ControlEvent::VolumeUp,
        ControlEvent::VolumeDown,
    ] {
        assert!(matches!(
            session.send_control(event, NOW + 4),
            Err(ProtocolError::InvalidStateTransition)
        ));
    }
}

#[test]
fn host_sends_touch_cancel_before_failing_session_and_clears_touch_on_drop() {
    use openmirror_core::wire::{ControlEvent, TouchAction, TouchEvent};

    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut companion_session) =
        pair_host(&mut session, &peer, &companion_id, NOW + 1);

    let down = ControlEvent::Touch(TouchEvent {
        pointer_id: 3,
        action: TouchAction::Down,
        x: 0.4,
        y: 0.6,
    });
    session.send_control(down.clone(), NOW + 2).unwrap();
    let sealed = peer.recv().unwrap();
    let opened = companion_session.open(&sealed).unwrap();
    assert_eq!(
        openmirror_core::wire::decode_control(&opened.payload).unwrap(),
        down
    );

    // Malformed encrypted frame fails the session while the fake link is still writable.
    peer.send(Frame {
        kind: FrameKind::Capability,
        payload: vec![0xFF; 4],
    });
    session.poll(NOW + 3, Duration::ZERO);
    assert_ne!(session.snapshot().status, HostStatus::Connected);
    let sealed_cancel = peer.recv().expect("best-effort touch cancel frame");
    assert_eq!(sealed_cancel.kind, FrameKind::Control);
    let opened_cancel = companion_session.open(&sealed_cancel).unwrap();
    assert_eq!(
        openmirror_core::wire::decode_control(&opened_cancel.payload).unwrap(),
        ControlEvent::Touch(TouchEvent {
            pointer_id: 3,
            action: TouchAction::Cancel,
            x: 0.4,
            y: 0.6,
        })
    );

    // After reconnect no stale active touch leaks; Link drop also clears state.
    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let _session2 = run_session_handshake(
        &mut session,
        &peer2,
        &companion_id,
        identity.public(),
        NOW + 4,
        false,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    session
        .send_control(
            ControlEvent::Touch(TouchEvent {
                pointer_id: 0,
                action: TouchAction::Down,
                x: 0.1,
                y: 0.2,
            }),
            NOW + 5,
        )
        .unwrap();
    peer2.disconnect();
    session.poll(NOW + 6, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session
        .send_control(ControlEvent::VolumeUp, NOW + 6)
        .is_err());
}

#[test]
fn usb_pairing_omits_token_shows_same_sas_and_pins_trust_without_endpoint() {
    let (mut session, host_identity) = session_with_memory(NOW);
    let (peer, link) = FakePeer::pair();
    session.attach_usb_link(Box::new(link));

    let companion_id = KeyPair::generate();
    let mut companion = PairingCompanion::new_usb(companion_id.clone(), NOW).unwrap();
    assert!(companion.payload().is_none());
    let hello = companion.hello();
    assert_eq!(hello.token_proof, None);
    assert!(!String::from_utf8(
        encode_pairing_message(&PairingMessage::Hello(hello.clone())).unwrap()
    )
    .unwrap()
    .contains("token_proof"));
    peer.send(pairing_frame(&PairingMessage::Hello(hello)));
    session.poll(NOW, Duration::ZERO);

    let response = decode_pairing(&peer.recv().expect("host pairing response"));
    let PairingMessage::Response(response) = response else {
        panic!("expected pairing response");
    };
    assert_eq!(response.token_proof, None);
    companion.handle_response(&response).unwrap();
    match session.snapshot().status {
        HostStatus::PairingSas {
            sas_digits,
            sas_words,
            host_confirmed,
        } => {
            assert_eq!(sas_digits, companion.sas_digits().unwrap());
            assert_eq!(sas_words, companion.sas().unwrap());
            assert!(!host_confirmed);
        }
        other => panic!("expected USB pairing SAS, got {other:?}"),
    }
    assert!(session.trusted_peers().is_empty());

    let companion_confirm = companion.confirm_sas().unwrap();
    peer.send(pairing_frame(&PairingMessage::Confirm(companion_confirm)));
    session.poll(NOW, Duration::ZERO);
    assert!(session.trusted_peers().is_empty());
    session.confirm_sas(NOW).unwrap();
    let host_confirm = decode_pairing(&peer.recv().expect("host confirm"));
    let PairingMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected host confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(companion.is_complete());

    let peers = session.trusted_peers();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].public_key, companion_id.public());
    assert_eq!(peers[0].endpoint, None);
    assert_eq!(
        companion.trusted_peer().unwrap().public_key,
        host_identity.public()
    );
    assert_eq!(companion.trusted_peer().unwrap().endpoint, None);

    let keys = companion.session_keys().unwrap();
    let mut encrypted = EncryptedSession::new(keys, Role::Companion);
    expect_capability(&peer, &mut encrypted);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
}

#[test]
fn lan_link_rejects_tokenless_usb_pairing_hello() {
    let (mut session, _host_identity) = session_with_memory(NOW);
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let companion_id = KeyPair::generate();
    let companion = PairingCompanion::new_usb(companion_id, NOW).unwrap();
    peer.send(pairing_frame(&PairingMessage::Hello(companion.hello())));
    session.poll(NOW, Duration::ZERO);

    assert!(peer.recv().is_none());
    assert!(session.trusted_peers().is_empty());
    assert!(!matches!(
        session.snapshot().status,
        HostStatus::PairingSas { .. }
    ));
    assert!(session.snapshot().error.is_some());
}

#[test]
fn trusted_usb_companion_reconnects_over_fresh_usb_link_without_qr() {
    let (mut session, host_identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    {
        let (peer, link) = FakePeer::pair();
        session.attach_usb_link(Box::new(link));
        let mut companion = PairingCompanion::new_usb(companion_id.clone(), NOW).unwrap();
        peer.send(pairing_frame(&PairingMessage::Hello(companion.hello())));
        session.poll(NOW, Duration::ZERO);
        let PairingMessage::Response(response) =
            decode_pairing(&peer.recv().expect("pairing response"))
        else {
            panic!("expected response");
        };
        companion.handle_response(&response).unwrap();
        let confirm = companion.confirm_sas().unwrap();
        peer.send(pairing_frame(&PairingMessage::Confirm(confirm)));
        session.poll(NOW, Duration::ZERO);
        session.confirm_sas(NOW).unwrap();
        let PairingMessage::Confirm(host_confirm) =
            decode_pairing(&peer.recv().expect("host confirm"))
        else {
            panic!("expected confirm");
        };
        companion.handle_confirm(&host_confirm).unwrap();
        assert_eq!(session.snapshot().status, HostStatus::Connected);
        peer.disconnect();
        session.poll(NOW, Duration::ZERO);
    }
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);

    let (peer, link) = FakePeer::pair();
    session.attach_usb_link(Box::new(link));
    let _encrypted = run_session_handshake(
        &mut session,
        &peer,
        &companion_id,
        host_identity.public(),
        NOW + 5,
        false,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);
    assert_eq!(session.trusted_peers()[0].endpoint, None);
}

#[test]
fn host_reconnect_backoff_is_bounded_and_resets_after_success_and_end_session() {
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let host_pub = identity.public();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let _ = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    assert_eq!(session.reconnect_attempts(), 0);
    assert_eq!(session.snapshot().retry_in_ms, None);

    // A dropped session starts Reconnecting with the initial 500 ms delay (not rounded to 1 s).
    let dropped_ms = (NOW + 2) * 1000;
    peer.disconnect();
    session.poll_ms(dropped_ms, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert_eq!(session.reconnect_attempts(), 1);
    let initial_retry = session.snapshot().retry_in_ms.expect("retry delay");
    assert!(
        (500..=600).contains(&initial_retry),
        "initial retry {initial_retry} ms must honor 500 ms plus <=20% jitter"
    );
    let retry_deadline = dropped_ms + initial_retry;
    assert!(!session.reconnect_due_ms(retry_deadline - 1));
    assert!(session.reconnect_due_ms(retry_deadline));

    // Repeated failed reconnects grow exponentially, stay bounded, and never exceed the cap.
    let mut delays = vec![initial_retry];
    let mut clock = NOW + 10;
    for _ in 0..8 {
        let (failed_peer, failed_link) = FakePeer::pair();
        session.attach_link(Box::new(failed_link));
        failed_peer.disconnect();
        session.poll(clock, Duration::ZERO);
        assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
        let retry = session.snapshot().retry_in_ms.expect("retry delay");
        assert!(
            (500..=30_000).contains(&retry),
            "retry delay {retry} ms out of bounds"
        );
        assert!(
            retry >= *delays.last().unwrap(),
            "delays regressed: {delays:?}"
        );
        delays.push(retry);
        clock += 100;
    }
    assert_eq!(*delays.last().unwrap(), 30_000);
    assert_eq!(session.reconnect_attempts(), 9);

    // A successful trusted reconnect resets the backoff.
    let (peer_ok, link_ok) = FakePeer::pair();
    session.attach_link(Box::new(link_ok));
    let _ = run_session_handshake(
        &mut session,
        &peer_ok,
        &companion_id,
        host_pub,
        clock + 1,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.reconnect_attempts(), 0);
    assert_eq!(session.snapshot().retry_in_ms, None);

    // End session clears the link/session and stops any backoff while keeping Trust.
    session.end_session(clock + 2);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert_eq!(snapshot.retry_in_ms, None);
    assert_eq!(snapshot.link_kind, None);
    assert_eq!(session.reconnect_attempts(), 0);
    assert!(!session.has_link());
    assert!(!session.can_send_control());
    assert!(session.video_frame().is_none());
    assert_eq!(session.trusted_peers().len(), 1);
    assert!(snapshot.qr_json.is_some());
    assert!(session.reconnect_paused());

    // A fresh trusted reconnect after ending resets backoff again and starts at the initial delay
    // if it later drops.
    let (peer_after, link_after) = FakePeer::pair();
    session.attach_link(Box::new(link_after));
    let _ = run_session_handshake(
        &mut session,
        &peer_after,
        &companion_id,
        host_pub,
        clock + 3,
        false,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(!session.reconnect_paused());
    peer_after.disconnect();
    session.poll(clock + 4, Duration::ZERO);
    assert_eq!(session.reconnect_attempts(), 1);
    let retry = session.snapshot().retry_in_ms.expect("retry delay");
    assert!((500..=600).contains(&retry));
}

#[test]
fn host_manual_reconnect_resets_backoff_and_waits_for_pinned_phone() {
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let host_pub = identity.public();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let _ = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    peer.disconnect();
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert_eq!(session.reconnect_attempts(), 1);
    let retry_at = session.snapshot().retry_in_ms.expect("retry delay");
    assert!(!session.reconnect_due_ms((NOW + 2) * 1000 + retry_at - 1));

    // Manual reconnect for an untrusted key is rejected.
    let stranger = KeyPair::generate();
    assert!(!session.reconnect_trusted(&stranger.public()));

    // Manual reconnect resets backoff and becomes an immediate wait for the pinned phone.
    let now_ms = (NOW + 3) * 1000;
    assert!(session.reconnect_trusted(&companion_id.public()));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Reconnecting);
    assert_eq!(snapshot.retry_in_ms, None);
    assert!(snapshot.error.is_none());
    assert_eq!(session.reconnect_attempts(), 0);
    assert!(!session.reconnect_paused());
    assert!(session.reconnect_due_ms(now_ms));

    // The Host waits for the pinned Companion to dial in; polling alone does not connect.
    session.tick_ms(now_ms);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(!session.has_link());

    // The pinned Companion's fresh handshake completes the reconnect.
    let (peer_again, link_again) = FakePeer::pair();
    session.attach_link(Box::new(link_again));
    let _ = run_session_handshake(
        &mut session,
        &peer_again,
        &companion_id,
        host_pub,
        NOW + 4,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.reconnect_attempts(), 0);
}

#[test]
fn device_name_update_fails_honestly_when_trust_write_fails() {
    let identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let original = TrustedPeer {
        public_key: companion_id.public(),
        name: "Original Phone".into(),
        endpoint: None,
        paired_at: NOW,
    };
    let mut inner = InMemoryTrustStore::new();
    inner.add(original.clone()).unwrap();
    let mut session = HostSession::new(
        identity.clone(),
        Box::new(FailingAddTrustStore { inner }),
        endpoint(),
        NOW,
    )
    .unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));

    let mut initiator =
        SessionInitiator::new(companion_id.clone(), Role::Companion, identity.public())
            .with_device_name("Renamed Phone");
    let hello = initiator.hello();
    peer.send(handshake_frame(&SessionHandshakeMessage::Hello(hello)));
    session.poll(NOW + 1, Duration::ZERO);
    let SessionHandshakeMessage::Response(response) = decode_handshake(&peer.recv().unwrap())
    else {
        panic!("expected session response");
    };
    initiator.handle_response(&response).unwrap();
    let confirm = initiator.confirm().unwrap();
    let SessionHandshakeMessage::Confirm(host_confirm) = decode_handshake(&peer.recv().unwrap())
    else {
        panic!("expected host session confirm");
    };
    initiator.handle_confirm(&host_confirm).unwrap();
    peer.send(handshake_frame(&SessionHandshakeMessage::Confirm(confirm)));
    session.poll(NOW + 2, Duration::ZERO);

    assert!(
        peer.recv().is_none(),
        "failed trust update must not connect"
    );
    assert!(peer.is_dropped());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Reconnecting);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|err| err.contains("trust store write failed")));
    assert_eq!(snapshot.peer_name.as_deref(), Some("Original Phone"));
    assert_eq!(session.trusted_peers(), vec![original]);
}

#[test]
fn host_manual_reconnect_accepts_only_selected_trusted_peer() {
    let identity = KeyPair::generate();
    let selected_id = KeyPair::generate();
    let other_id = KeyPair::generate();
    let host_pub = identity.public();
    let selected = TrustedPeer {
        public_key: selected_id.public(),
        name: "Selected Phone".into(),
        endpoint: None,
        paired_at: NOW,
    };
    let other = TrustedPeer {
        public_key: other_id.public(),
        name: "Other Phone".into(),
        endpoint: None,
        paired_at: NOW + 1,
    };
    let mut trust = InMemoryTrustStore::new();
    trust.add(selected.clone()).unwrap();
    trust.add(other.clone()).unwrap();
    let mut session = HostSession::new(identity, Box::new(trust), endpoint(), NOW).unwrap();

    assert!(session.reconnect_trusted(&selected.public_key));
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert_eq!(
        session.snapshot().peer_name.as_deref(),
        Some("Selected Phone")
    );

    // An unrelated trusted phone's Hello is rejected and dropped without disturbing selected state.
    let (other_peer, other_link) = FakePeer::pair();
    session.attach_link(Box::new(other_link));
    let other_initiator = SessionInitiator::new(other_id.clone(), Role::Companion, host_pub)
        .with_device_name("Renamed Other");
    other_peer.send(handshake_frame(&SessionHandshakeMessage::Hello(
        other_initiator.hello(),
    )));
    session.poll(NOW + 1, Duration::ZERO);
    assert!(other_peer.is_dropped());
    assert!(other_peer.recv().is_none());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Reconnecting);
    assert_eq!(snapshot.peer_name.as_deref(), Some("Selected Phone"));
    assert!(snapshot.error.is_none());
    assert_eq!(snapshot.retry_in_ms, None);
    assert_eq!(session.reconnect_attempts(), 0);
    assert!(!session.has_link());
    let peers = session.trusted_peers();
    assert_eq!(peers.len(), 2);
    assert_eq!(
        peers
            .iter()
            .find(|peer| peer.public_key == selected.public_key)
            .unwrap()
            .name,
        "Selected Phone"
    );
    assert_eq!(
        peers
            .iter()
            .find(|peer| peer.public_key == other.public_key)
            .unwrap()
            .name,
        "Other Phone"
    );

    // The selected trusted phone still completes the reconnect.
    let (selected_peer, selected_link) = FakePeer::pair();
    session.attach_link(Box::new(selected_link));
    let _ = run_session_handshake(
        &mut session,
        &selected_peer,
        &selected_id,
        host_pub,
        NOW + 2,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(
        session.snapshot().peer_name.as_deref(),
        Some("Selected Phone")
    );
}

#[test]
fn lan_aoa_and_adb_links_carry_only_encrypted_control_and_video_and_reject_tamper_replay() {
    for kind in [LinkKind::Lan, LinkKind::UsbAoa, LinkKind::UsbAdb] {
        let host_identity = KeyPair::generate();
        let companion_id = KeyPair::generate();
        let mut store = InMemoryTrustStore::new();
        store
            .add(TrustedPeer {
                public_key: companion_id.public(),
                name: "Phone".into(),
                endpoint: Some(endpoint()),
                paired_at: NOW,
            })
            .unwrap();
        let mut session =
            HostSession::new(host_identity.clone(), Box::new(store), endpoint(), NOW).unwrap();
        let (peer, link) = FakePeer::pair();
        let record = WireRecord::default();
        let wrapped = RecordingLink {
            inner: link,
            record: record.clone(),
        };
        match kind {
            LinkKind::Lan => session.attach_link(Box::new(wrapped)),
            LinkKind::UsbAoa => session.attach_usb_link(Box::new(wrapped)),
            LinkKind::UsbAdb => session.attach_adb_link(Box::new(wrapped)),
        }
        assert_eq!(session.snapshot().link_kind, Some(kind));

        let mut companion_session = run_session_handshake(
            &mut session,
            &peer,
            &companion_id,
            host_identity.public(),
            NOW + 1,
            true,
        );
        assert_eq!(session.snapshot().status, HostStatus::Connected);

        // Host -> Companion: encrypted Control.
        let control_event = ControlEvent::Nav(NavAction::Home);
        session
            .send_control(control_event.clone(), NOW + 2)
            .unwrap();
        let control_frame = peer.recv().expect("host control frame");
        assert_eq!(control_frame.kind, FrameKind::Control);
        assert_eq!(
            decode_control(&companion_session.open(&control_frame).unwrap().payload).unwrap(),
            control_event
        );

        // Companion -> Host: encrypted Video packet.
        let (config_bytes, frames) = h264_config_and_frames(1);
        peer.send(sealed_video(
            &mut companion_session,
            &video_config_packet(config_bytes),
        ));
        session.poll(NOW + 2, Duration::ZERO);
        let frame_packet = video_frame_packet(1, frames[0].clone());
        let sealed_frame = sealed_video(&mut companion_session, &frame_packet);
        peer.send(sealed_frame.clone());
        session.poll(NOW + 2, Duration::ZERO);
        assert!(session.video_frame().is_some());

        // No plaintext control, video packet, or capability JSON appears in raw wire bytes.
        assert!(
            !record.contains(&encode_control(&control_event).unwrap()),
            "control plaintext leaked on {kind:?}"
        );
        assert!(
            !record.contains(&encode_video_packet(&frame_packet).unwrap()),
            "video plaintext leaked on {kind:?}"
        );
        assert!(
            !record.contains(b"video_capability"),
            "capability plaintext leaked on {kind:?}"
        );
        assert!(record.frames() >= 5, "expected recorded wire frames");

        // Tampered ciphertext tears down the encrypted session on every Link path.
        let mut tampered = sealed_video(
            &mut companion_session,
            &video_frame_packet(2, frames[0].clone()),
        );
        tampered.payload[10] ^= 0x80;
        peer.send(tampered);
        session.poll(NOW + 3, Duration::ZERO);
        assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
        assert_eq!(session.snapshot().link_kind, None);

        // Fresh handshake on the same Link kind: a replayed frame is rejected.
        let (peer2, link2) = FakePeer::pair();
        let record2 = WireRecord::default();
        let wrapped2 = RecordingLink {
            inner: link2,
            record: record2.clone(),
        };
        match kind {
            LinkKind::Lan => session.attach_link(Box::new(wrapped2)),
            LinkKind::UsbAoa => session.attach_usb_link(Box::new(wrapped2)),
            LinkKind::UsbAdb => session.attach_adb_link(Box::new(wrapped2)),
        }
        let mut companion_session2 = run_session_handshake(
            &mut session,
            &peer2,
            &companion_id,
            host_identity.public(),
            NOW + 4,
            false,
        );
        assert_eq!(session.snapshot().status, HostStatus::Connected);
        let replay_frame = sealed_video(
            &mut companion_session2,
            &video_frame_packet(3, frames[0].clone()),
        );
        peer2.send(replay_frame.clone());
        session.poll(NOW + 4, Duration::ZERO);
        assert_eq!(session.snapshot().status, HostStatus::Connected);
        peer2.send(replay_frame);
        session.poll(NOW + 5, Duration::ZERO);
        assert_eq!(
            session.snapshot().status,
            HostStatus::Reconnecting,
            "replayed frame must be rejected on {kind:?}"
        );
    }
}

#[test]
fn link_manager_prefers_lan_then_aoa_and_switches_with_stream_isolation() {
    use openmirror_core::wire::{TouchAction, TouchEvent};

    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let host_pub = identity.public();
    let (peer_lan0, link_lan0) = FakePeer::pair();
    session.attach_link(Box::new(link_lan0));
    let (_companion, _initial_session) =
        pair_host(&mut session, &peer_lan0, &companion_id, NOW + 1);
    peer_lan0.disconnect();
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);

    // Fall back to AOA USB.
    let (peer_usb, link_usb) = FakePeer::pair();
    session.attach_usb_link(Box::new(link_usb));
    let mut usb_session = run_session_handshake(
        &mut session,
        &peer_usb,
        &companion_id,
        host_pub,
        NOW + 3,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.snapshot().link_kind, Some(LinkKind::UsbAoa));

    // Active touch is cancelled on the old USB link before switching away.
    let down = ControlEvent::Touch(TouchEvent {
        pointer_id: 7,
        action: TouchAction::Down,
        x: 0.4,
        y: 0.6,
    });
    session.send_control(down.clone(), NOW + 4).unwrap();
    let sealed_down = peer_usb.recv().expect("touch down on usb");
    let opened = usb_session.open(&sealed_down).unwrap();
    assert_eq!(
        openmirror_core::wire::decode_control(&opened.payload).unwrap(),
        down
    );

    // ADB is lower priority than AOA and is rejected/dropped without disturbing the session.
    let (peer_adb, link_adb) = FakePeer::pair();
    session.attach_adb_link(Box::new(link_adb));
    assert_eq!(session.snapshot().link_kind, Some(LinkKind::UsbAoa));
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(peer_adb.is_dropped());

    // LAN arrives: tear down the old encrypted session/decoder/touch and require a fresh handshake.
    let (peer_lan, link_lan) = FakePeer::pair();
    session.attach_link(Box::new(link_lan));
    assert_eq!(session.snapshot().link_kind, Some(LinkKind::Lan));
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session.video_frame().is_none());
    assert!(!session.can_send_control());
    assert!(session
        .send_control(ControlEvent::VolumeUp, NOW + 5)
        .is_err());
    assert!(peer_usb.is_dropped());
    let sealed_cancel = peer_usb.recv().expect("touch cancel on old usb link");
    let opened_cancel = usb_session.open(&sealed_cancel).unwrap();
    assert_eq!(
        openmirror_core::wire::decode_control(&opened_cancel.payload).unwrap(),
        ControlEvent::Touch(TouchEvent {
            pointer_id: 7,
            action: TouchAction::Cancel,
            x: 0.4,
            y: 0.6,
        })
    );

    let mut lan_session = run_session_handshake(
        &mut session,
        &peer_lan,
        &companion_id,
        host_pub,
        NOW + 6,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.can_send_control());

    // A frame sealed with the old USB session keys is rejected on the new LAN session and cannot
    // leak a video frame or control into it.
    let old_replay = usb_session
        .seal(&Frame {
            kind: FrameKind::Heartbeat,
            payload: vec![1, 2, 3],
        })
        .unwrap();
    peer_lan.send(old_replay);
    session.poll(NOW + 7, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session.video_frame().is_none());
    assert!(!session.can_send_control());
    assert!(session
        .send_control(ControlEvent::Nav(NavAction::Home), NOW + 7)
        .is_err());

    // Fresh trusted handshake on a new Link re-keys and resets replay/sequence state: sequence 1
    // on the new session is accepted.
    let (peer_lan2, link_lan2) = FakePeer::pair();
    session.attach_link(Box::new(link_lan2));
    let mut lan_session2 = run_session_handshake(
        &mut session,
        &peer_lan2,
        &companion_id,
        host_pub,
        NOW + 8,
        true,
    );
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    let fresh_frame = lan_session2
        .seal(&Frame {
            kind: FrameKind::Heartbeat,
            payload: vec![4, 5, 6],
        })
        .unwrap();
    peer_lan2.send(fresh_frame);
    session.poll(NOW + 9, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.can_send_control());

    // Late frames on the dropped old LAN link never reach the active session.
    peer_lan.send(
        lan_session
            .seal(&Frame {
                kind: FrameKind::Heartbeat,
                payload: vec![9],
            })
            .unwrap(),
    );
    session.poll(NOW + 9, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Connected);

    // While LAN is active, USB candidates are rejected and dropped.
    let (peer_usb2, link_usb2) = FakePeer::pair();
    session.attach_usb_link(Box::new(link_usb2));
    assert_eq!(session.snapshot().link_kind, Some(LinkKind::Lan));
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(peer_usb2.is_dropped());
}

#[test]
fn forget_trust_removes_persisted_pin_endpoint_and_stops_reconnect_attempts() {
    let dir = temp_dir("forget");
    let trust_path = dir.join("trust.json");
    let host_identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let host_pub = host_identity.public();
    let mut session = {
        let store = FileTrustStore::open(&trust_path).unwrap();
        HostSession::new(host_identity, Box::new(store), endpoint(), NOW).unwrap()
    };
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let _ = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    assert_eq!(session.trusted_peers()[0].endpoint, None);

    peer.disconnect();
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert_eq!(session.reconnect_attempts(), 1);

    let peer_key = companion_id.public();
    assert!(session.forget_trust(&peer_key).unwrap());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot.trusted_peers.is_empty());
    assert_eq!(snapshot.retry_in_ms, None);
    assert_eq!(session.reconnect_attempts(), 0);
    assert!(!session.has_link());
    assert!(snapshot.error.is_none());
    assert!(session.reconnect_paused());

    let reopened = FileTrustStore::open(&trust_path).unwrap();
    assert!(reopened.list().is_empty());

    // The removed peer's pinned handshake can no longer reconnect automatically.
    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let initiator = SessionInitiator::new(companion_id.clone(), Role::Companion, host_pub);
    peer2.send(handshake_frame(&SessionHandshakeMessage::Hello(
        initiator.hello(),
    )));
    session.poll(NOW + 3, Duration::ZERO);
    assert!(peer2.recv().is_none());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.trusted_peers().is_empty());

    // Forgetting an active trusted peer also tears down the session immediately.
    let (peer4, link4) = FakePeer::pair();
    session.attach_link(Box::new(link4));
    let (_companion4, _) = pair_host(&mut session, &peer4, &companion_id, NOW + 5);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert!(session.forget_current_trust().unwrap());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.trusted_peers().is_empty());
    assert!(!session.has_link());
    assert!(!session.can_send_control());
    assert!(peer4.is_dropped());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn forget_trust_sends_encrypted_revoke_and_receiving_revoke_removes_trust() {
    let (mut session, identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let host_pub = identity.public();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let peer_key = companion_id.public();
    assert!(session.forget_trust(&peer_key).unwrap());

    let sealed = peer.recv().expect("revoke frame sent before teardown");
    assert_eq!(sealed.kind, FrameKind::TrustRevoke);
    let opened = encrypted.open(&sealed).unwrap();
    assert_eq!(opened.kind, FrameKind::TrustRevoke);
    assert_eq!(opened.payload, openmirror_core::wire::encode_trust_revoke());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.trusted_peers().is_empty());
    assert!(!session.has_link());
    assert!(peer.is_dropped());

    // Receiving an encrypted revoke from the trusted Companion forgets it and tears down.
    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let (_companion2, mut encrypted2) = pair_host(&mut session, &peer2, &companion_id, NOW + 3);
    assert_eq!(session.trusted_peers().len(), 1);
    let revoke = encrypted2
        .seal(&Frame {
            kind: FrameKind::TrustRevoke,
            payload: openmirror_core::wire::encode_trust_revoke(),
        })
        .unwrap();
    peer2.send(revoke);
    session.poll(NOW + 4, Duration::ZERO);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot.trusted_peers.is_empty());
    assert!(snapshot.qr_json.is_some());
    assert_eq!(snapshot.retry_in_ms, None);
    assert!(!session.has_link());
    assert!(!session.can_send_control());
    assert!(snapshot.error.is_none());
    assert!(peer2.is_dropped());
    assert!(session.reconnect_paused());

    // The revoked Companion cannot reconnect with the normal trusted handshake.
    let (peer3, link3) = FakePeer::pair();
    session.attach_link(Box::new(link3));
    let initiator = SessionInitiator::new(companion_id.clone(), Role::Companion, host_pub);
    peer3.send(handshake_frame(&SessionHandshakeMessage::Hello(
        initiator.hello(),
    )));
    session.poll(NOW + 5, Duration::ZERO);
    assert!(peer3.recv().is_none());
    assert!(session.trusted_peers().is_empty());
}

#[test]
fn local_forget_trust_write_failure_keeps_session_and_sends_no_revoke() {
    let identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let mut session = HostSession::new(
        identity,
        Box::new(FailingRemoveTrustStore {
            inner: InMemoryTrustStore::new(),
        }),
        endpoint(),
        NOW,
    )
    .unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, _encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let peer_key = companion_id.public();

    assert!(session.forget_trust(&peer_key).is_err());

    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Connected);
    assert_eq!(snapshot.trusted_peers.len(), 1);
    assert_eq!(snapshot.trusted_peers[0].public_key, peer_key);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|err| err.contains("trust store remove failed")));
    assert!(session.has_link());
    assert!(session.can_send_control());
    assert!(!session.reconnect_paused());
    assert!(
        peer.recv().is_none(),
        "failed local forget must not notify peer"
    );
}

#[test]
fn received_revoke_trust_write_failure_tears_down_and_surfaces_error() {
    let identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let mut session = HostSession::new(
        identity,
        Box::new(FailingRemoveTrustStore {
            inner: InMemoryTrustStore::new(),
        }),
        endpoint(),
        NOW,
    )
    .unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let revoke = encrypted
        .seal(&Frame {
            kind: FrameKind::TrustRevoke,
            payload: openmirror_core::wire::encode_trust_revoke(),
        })
        .unwrap();
    peer.send(revoke);
    session.poll(NOW + 2, Duration::ZERO);

    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Reconnecting);
    assert_eq!(snapshot.trusted_peers.len(), 1);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|err| err.contains("trust store remove failed")));
    assert!(!session.has_link());
    assert!(peer.is_dropped());
    assert!(!session.can_send_control());
}

#[test]
fn invalid_trust_revoke_payload_is_rejected_and_keeps_trust() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let bad = encrypted
        .seal(&Frame {
            kind: FrameKind::TrustRevoke,
            payload: vec![2],
        })
        .unwrap();
    peer.send(bad);
    session.poll(NOW + 2, Duration::ZERO);
    assert_eq!(session.trusted_peers().len(), 1);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session
        .snapshot()
        .error
        .as_deref()
        .is_some_and(|error| error.contains("unsupported protocol version")));
    assert!(peer.is_dropped());
}

#[test]
fn pairing_trust_write_failure_sends_no_capability_and_pins_nothing() {
    let identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let mut session = HostSession::new(
        identity,
        Box::new(FailingAddTrustStore {
            inner: InMemoryTrustStore::new(),
        }),
        endpoint(),
        NOW,
    )
    .unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    peer.send(pairing_frame(&PairingMessage::Confirm(
        companion.confirm_sas().unwrap(),
    )));
    session.poll(NOW + 2, Duration::ZERO);

    let error = session.confirm_sas(NOW + 3).unwrap_err();
    assert!(error.to_string().contains("trust store write failed"));
    let host_confirm = decode_pairing(&peer.recv().expect("host confirm"));
    let PairingMessage::Confirm(host_confirm) = host_confirm else {
        panic!("expected host confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    assert!(
        companion.is_complete(),
        "cryptographic pairing completed before Trust persistence failed"
    );
    assert!(peer.recv().is_none());
    assert!(peer.is_dropped());
    assert!(session.trusted_peers().is_empty());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|error| error.contains("trust store write failed")));
    let fresh = PairingPayload::decode(&snapshot.qr_json.expect("fresh QR after failure")).unwrap();
    assert!(!fresh.is_expired(NOW + 3));
}

#[test]
fn pairing_capability_send_failure_restores_previous_trust_and_retries() {
    let host_identity = KeyPair::generate();
    let companion_id = KeyPair::generate();
    let previous = TrustedPeer {
        public_key: companion_id.public(),
        name: "Original Phone".into(),
        endpoint: None,
        paired_at: NOW - 100,
    };
    let mut trust = InMemoryTrustStore::new();
    trust.add(previous.clone()).unwrap();
    let mut session = HostSession::new(host_identity, Box::new(trust), endpoint(), NOW).unwrap();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let mut companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);
    peer.send(pairing_frame(&PairingMessage::Confirm(
        companion.confirm_sas().unwrap(),
    )));
    session.poll(NOW + 2, Duration::ZERO);
    peer.fail_capability_send();

    let error = session.confirm_sas(NOW + 3).unwrap_err();
    assert!(error.to_string().contains("capability write failed"));
    let _host_confirm = peer.recv().expect("host confirm");
    assert!(peer.recv().is_none());
    assert!(peer.is_dropped());
    assert_eq!(session.trusted_peers(), vec![previous]);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot.qr_json.is_some());

    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let _ = pair_host(&mut session, &peer2, &companion_id, NOW + 4);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);
    assert_eq!(session.trusted_peers()[0].name, "Android phone");
}

#[test]
fn host_rejects_sas_drops_link_rotates_qr_without_trust_and_retries() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let old_token = session.qr_payload().token;
    let _companion = start_pairing(&mut session, &peer, &companion_id, NOW + 1);

    session.reject_sas(NOW + 2).unwrap();
    assert!(peer.is_dropped());
    assert!(session.trusted_peers().is_empty());
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Disconnected);
    assert!(snapshot
        .error
        .as_deref()
        .is_some_and(|error| error.contains("rejected")));
    let fresh =
        PairingPayload::decode(&snapshot.qr_json.expect("fresh QR after rejection")).unwrap();
    assert_ne!(fresh.token, old_token);
    assert!(!fresh.is_expired(NOW + 2));

    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let _ = pair_host(&mut session, &peer2, &companion_id, NOW + 3);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);
}

#[test]
fn valid_notifications_stack_expire_and_dismiss_while_session_stays_healthy() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);

    let first = NotificationPayload {
        version: 1,
        app_label: "Messages".into(),
        title: "Alex".into(),
        text: "Dinner at 7?".into(),
    };
    let first_received_ms = (NOW + 2) * 1000;
    peer.send(
        encrypted
            .seal(&Frame {
                kind: FrameKind::Notification,
                payload: encode_notification(&first).unwrap(),
            })
            .unwrap(),
    );
    session.poll_ms(first_received_ms, Duration::ZERO);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Connected);
    assert_eq!(snapshot.notifications.len(), 1);
    let first_banner = &snapshot.notifications[0];
    assert_eq!(first_banner.app_label, "Messages");
    assert_eq!(first_banner.title, "Alex");
    assert_eq!(first_banner.text, "Dinner at 7?");
    assert_eq!(
        first_banner.expires_at_ms,
        first_received_ms + NOTIFICATION_BANNER_DURATION_MS
    );

    let second = NotificationPayload {
        version: 1,
        app_label: "Calendar".into(),
        title: "Standup".into(),
        text: "Starts in 10 minutes".into(),
    };
    let second_received_ms = first_received_ms + 1000;
    peer.send(
        encrypted
            .seal(&Frame {
                kind: FrameKind::Notification,
                payload: encode_notification(&second).unwrap(),
            })
            .unwrap(),
    );
    session.poll_ms(second_received_ms, Duration::ZERO);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.notifications.len(), 2);
    assert_eq!(snapshot.notifications[1].app_label, "Calendar");

    // The existing Notifications control remains separate and functional.
    session
        .send_control_ms(
            ControlEvent::Nav(NavAction::Notifications),
            second_received_ms,
        )
        .unwrap();
    let sealed_control = peer.recv().expect("encrypted Notifications control");
    assert_eq!(sealed_control.kind, FrameKind::Control);
    assert_eq!(
        decode_control(&encrypted.open(&sealed_control).unwrap().payload).unwrap(),
        ControlEvent::Nav(NavAction::Notifications)
    );

    // Manual dismiss removes only the requested banner.
    let first_id = snapshot.notifications[0].id;
    assert!(session.dismiss_notification(first_id));
    assert!(!session.dismiss_notification(first_id));
    let snapshot = session.snapshot();
    assert_eq!(snapshot.notifications.len(), 1);
    assert_eq!(snapshot.notifications[0].app_label, "Calendar");
    assert_eq!(snapshot.status, HostStatus::Connected);

    // The remaining banner auto-dismisses after five seconds.
    let expires_at_ms = snapshot.notifications[0].expires_at_ms;
    session.tick_ms(expires_at_ms - 1);
    assert_eq!(session.snapshot().notifications.len(), 1);
    session.tick_ms(expires_at_ms);
    assert!(session.snapshot().notifications.is_empty());
    assert_eq!(session.snapshot().status, HostStatus::Connected);

    // Ending the session clears any banner immediately and keeps Trust.
    peer.send(
        encrypted
            .seal(&Frame {
                kind: FrameKind::Notification,
                payload: encode_notification(&first).unwrap(),
            })
            .unwrap(),
    );
    session.poll_ms(expires_at_ms + 1, Duration::ZERO);
    assert_eq!(session.snapshot().notifications.len(), 1);
    session.end_session_ms(expires_at_ms + 2);
    assert!(session.snapshot().notifications.is_empty());
    assert_eq!(session.trusted_peers().len(), 1);
}

#[test]
fn notification_banner_stack_is_bounded_to_recent_entries() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);

    for index in 0..(MAX_NOTIFICATION_BANNERS + 2) {
        let payload = NotificationPayload {
            version: 1,
            app_label: "Messages".into(),
            title: "Alex".into(),
            text: format!("Alert {index}"),
        };
        peer.send(
            encrypted
                .seal(&Frame {
                    kind: FrameKind::Notification,
                    payload: encode_notification(&payload).unwrap(),
                })
                .unwrap(),
        );
        session.poll_ms((NOW + 2 + index as u64) * 1000, Duration::ZERO);
    }
    let snapshot = session.snapshot();
    assert_eq!(snapshot.notifications.len(), MAX_NOTIFICATION_BANNERS);
    assert_eq!(snapshot.notifications.first().unwrap().text, "Alert 2");
    assert_eq!(
        snapshot.notifications.last().unwrap().text,
        format!("Alert {}", MAX_NOTIFICATION_BANNERS + 1)
    );
}

#[test]
fn malformed_and_unknown_version_notifications_are_rejected_without_dropping_session() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);

    let bad_payloads: Vec<(&str, Vec<u8>)> = vec![
        ("invalid json", b"{".to_vec()),
        (
            "missing text",
            br#"{"version":1,"app_label":"Messages","title":"Alex"}"#.to_vec(),
        ),
        (
            "wrong field type",
            br#"{"version":1,"app_label":"Messages","title":"Alex","text":7}"#.to_vec(),
        ),
        (
            "extra field",
            br#"{"version":1,"app_label":"Messages","title":"Alex","text":"Hi","icon":"x"}"#
                .to_vec(),
        ),
        (
            "unsupported version",
            br#"{"version":2,"app_label":"Messages","title":"Alex","text":"Hi"}"#.to_vec(),
        ),
    ];
    for (index, (name, payload)) in bad_payloads.into_iter().enumerate() {
        peer.send(
            encrypted
                .seal(&Frame {
                    kind: FrameKind::Notification,
                    payload,
                })
                .unwrap(),
        );
        let now_ms = (NOW + 2) * 1000 + index as u64;
        session.poll_ms(now_ms, Duration::ZERO);
        let snapshot = session.snapshot();
        assert_eq!(snapshot.status, HostStatus::Connected, "{name}");
        assert!(snapshot.notifications.is_empty(), "{name}");
        assert!(snapshot.can_send_control, "{name}");
        assert!(snapshot.error.is_none(), "{name}");
        assert!(!peer.is_dropped(), "{name}");
    }

    // The healthy session keeps accepting valid Notifications and control afterward.
    let valid = NotificationPayload {
        version: 1,
        app_label: "Messages".into(),
        title: "Alex".into(),
        text: "Still connected".into(),
    };
    peer.send(
        encrypted
            .seal(&Frame {
                kind: FrameKind::Notification,
                payload: encode_notification(&valid).unwrap(),
            })
            .unwrap(),
    );
    session.poll_ms((NOW + 3) * 1000, Duration::ZERO);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.status, HostStatus::Connected);
    assert_eq!(snapshot.notifications.len(), 1);
    assert_eq!(snapshot.notifications[0].text, "Still connected");
    session
        .send_control(ControlEvent::Nav(NavAction::Home), NOW + 4)
        .unwrap();
    assert_eq!(
        peer.recv().expect("control after valid notification").kind,
        FrameKind::Control
    );
}

#[test]
fn replayed_or_tampered_notifications_are_rejected_without_showing_banners() {
    // Replaying a previously accepted Notification envelope fails closed.
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let valid = NotificationPayload {
        version: 1,
        app_label: "Messages".into(),
        title: "Alex".into(),
        text: "Hi".into(),
    };
    let sealed = encrypted
        .seal(&Frame {
            kind: FrameKind::Notification,
            payload: encode_notification(&valid).unwrap(),
        })
        .unwrap();
    peer.send(sealed.clone());
    session.poll_ms((NOW + 2) * 1000, Duration::ZERO);
    assert_eq!(session.snapshot().notifications.len(), 1);
    peer.send(sealed);
    session.poll_ms((NOW + 3) * 1000, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session.snapshot().notifications.is_empty());

    // Tampering with the encrypted Notification payload never reaches a banner.
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();
    let (peer, link) = FakePeer::pair();
    session.attach_link(Box::new(link));
    let (_companion, mut encrypted) = pair_host(&mut session, &peer, &companion_id, NOW + 1);
    let mut tampered = encrypted
        .seal(&Frame {
            kind: FrameKind::Notification,
            payload: encode_notification(&valid).unwrap(),
        })
        .unwrap();
    tampered.payload[10] ^= 0x80;
    peer.send(tampered);
    session.poll_ms((NOW + 2) * 1000, Duration::ZERO);
    assert_eq!(session.snapshot().status, HostStatus::Reconnecting);
    assert!(session.snapshot().notifications.is_empty());
}

#[test]
fn failed_pairing_offers_retry_and_pin_trust_only_after_a_valid_retry() {
    let (mut session, _identity) = session_with_memory(NOW);
    let companion_id = KeyPair::generate();

    // Tampered confirm fails closed, drops the link, stores no Trust, and rotates the offer.
    let (peer1, link1) = FakePeer::pair();
    session.attach_link(Box::new(link1));
    let mut companion = start_pairing(&mut session, &peer1, &companion_id, NOW + 1);
    let mut confirm = companion.confirm_sas().unwrap();
    confirm.confirm_mac[0] ^= 0x40;
    peer1.send(pairing_frame(&PairingMessage::Confirm(confirm)));
    session.poll(NOW + 2, Duration::ZERO);
    assert!(session.trusted_peers().is_empty());
    assert_eq!(session.snapshot().status, HostStatus::Disconnected);
    assert!(session.snapshot().error.is_some());
    assert!(session.snapshot().qr_json.is_some());
    assert!(peer1.is_dropped());

    // Retry on a fresh Link with the rotated QR succeeds and pins exactly one peer.
    let (peer2, link2) = FakePeer::pair();
    session.attach_link(Box::new(link2));
    let _ = pair_host(&mut session, &peer2, &companion_id, NOW + 3);
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    assert_eq!(session.trusted_peers().len(), 1);

    // Expired Pairing offer pins nothing, exposes a fresh QR, and a later retry succeeds.
    let (mut expired_session, _identity) = session_with_memory(NOW);
    let (peer3, link3) = FakePeer::pair();
    expired_session.attach_link(Box::new(link3));
    let _companion3 = start_pairing(&mut expired_session, &peer3, &companion_id, NOW + 1);
    expired_session.tick(NOW + 200);
    assert!(expired_session.trusted_peers().is_empty());
    assert_eq!(expired_session.snapshot().status, HostStatus::Disconnected);
    let qr = expired_session
        .snapshot()
        .qr_json
        .expect("fresh QR after expiry");
    let fresh = PairingPayload::decode(&qr).unwrap();
    assert!(!fresh.is_expired(NOW + 200));
    let (peer4, link4) = FakePeer::pair();
    expired_session.attach_link(Box::new(link4));
    let _ = pair_host(&mut expired_session, &peer4, &companion_id, NOW + 201);
    assert_eq!(expired_session.snapshot().status, HostStatus::Connected);
    assert_eq!(expired_session.trusted_peers().len(), 1);
}
