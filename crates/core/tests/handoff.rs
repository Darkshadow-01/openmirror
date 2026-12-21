// Phase 2d (#66) integration tests: USB <-> LAN handoff over loopback QUIC.
// The device side is the real `QuicServer` peer; both sides run the production
// handshake, framing and encryption code. The handoff state machine is driven
// with the real `HandoffAck` frames and the session id is asserted preserved
// across every leg.

use std::net::SocketAddr;
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::protocol::continuity::{
    HandoffAck, HandoffTransport, NotificationMessage, FRAME_TYPE_HANDOFF_ACK, STREAM_ID_CLIPBOARD,
    STREAM_ID_NOTIFICATIONS,
};
use openmirror_core::protocol::control::parse_clipboard_event;
use openmirror_core::protocol::replay_guard::ReplayGuard;
use openmirror_core::transport::handoff::{HandoffError, HandoffMachine, HandoffState};
use openmirror_core::transport::quic::framing::{
    open_frame, parse_envelope, seal_frame, EnvelopeDecoder,
};
use openmirror_core::transport::quic::handshake::derive_keys;
use openmirror_core::transport::quic::{
    connect, IncomingFrame, QuicConfig, QuicServer, QuicTransport,
};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);
const SESSION_ID: u64 = 0x1122_3344_5566_7788;

struct Pair {
    client: QuicTransport,
    device: QuicTransport,
}

fn bind_device(device_identity: &KeyPair, client_identity: &KeyPair) -> (QuicServer, SocketAddr) {
    let mut config = QuicConfig::new(device_identity.clone(), "phone");
    config.expected_peer = Some(client_identity.public().0);
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), config).expect("bind");
    let addr = server.local_addr().expect("addr");
    (server, addr)
}

async fn connect_pair(device_identity: &KeyPair, client_identity: &KeyPair) -> Pair {
    let (server, addr) = bind_device(device_identity, client_identity);
    let accept = tokio::spawn(async move { server.accept().await });
    let mut config = QuicConfig::new(client_identity.clone(), "desktop");
    config.expected_peer = Some(device_identity.public().0);
    let client = timeout(WAIT, connect(addr, config))
        .await
        .expect("connect timed out")
        .expect("connect");
    let device = timeout(WAIT, accept)
        .await
        .expect("accept timed out")
        .expect("accept task")
        .expect("device accept");
    Pair { client, device }
}

async fn next(transport: &mut QuicTransport) -> IncomingFrame {
    timeout(WAIT, transport.recv())
        .await
        .expect("recv timed out")
        .expect("recv")
}

#[tokio::test]
async fn handoff_cycle_keeps_session_id_and_opens_fresh_legs() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut machine = HandoffMachine::new(SESSION_ID);

    // LAN-only start: idle -> lan_fallback with fresh keys (epoch 1).
    let t = machine.lan_established().expect("lan fallback");
    assert_eq!(t.to, HandoffState::LanFallback);
    assert!(t.rekey);
    assert_eq!(machine.key_epoch(), 1);

    // Leg 1: clipboard travels encrypted on channel 4.
    let Pair {
        mut client,
        mut device,
    } = connect_pair(&device_identity, &client_identity).await;
    assert_eq!(client.sas(), device.sas());
    client.send_clipboard("leg1").await.expect("send leg1");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_CLIPBOARD);
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "leg1");

    // USB attached while on LAN: lan_fallback -> promoting_usb (fresh keys).
    let t = machine.usb_connected().expect("promoting");
    assert_eq!(t.to, HandoffState::PromotingUsb);
    assert!(t.rekey);

    // Device accepts the USB promotion with a handoff ack carrying the same id.
    let ack = machine.ack(HandoffTransport::Usb, true);
    device.send_handoff_ack(&ack).await.expect("send ack");
    let frame = next(&mut client).await;
    assert_eq!(frame.stream_id, 0);
    assert_eq!(frame.frame_type, FRAME_TYPE_HANDOFF_ACK);
    let decoded = HandoffAck::decode(&frame.payload).expect("ack decodes");
    let t = machine
        .apply_ack(&decoded)
        .expect("ack accepted")
        .expect("promotion applied");
    assert_eq!(t.to, HandoffState::UsbActive);
    assert_eq!(t.session_id, SESSION_ID);
    assert!(t.rekey);

    // USB unplugged with LAN reachable: usb_active -> lan_fallback, new leg.
    let epoch_before = machine.key_epoch();
    let t = machine.usb_lost(true).expect("lan fallback");
    assert_eq!(t.to, HandoffState::LanFallback);
    assert!(t.rekey);
    assert_eq!(machine.key_epoch(), epoch_before + 1);

    // Leg 2 opens a fresh QUIC connection with its own replay state: seq 0 is
    // valid again on the new leg, and the preserved session id still matches.
    let Pair {
        client: client2,
        device: mut device2,
    } = connect_pair(&device_identity, &client_identity).await;
    client2.send_clipboard("leg2").await.expect("send leg2");
    let frame = next(&mut device2).await;
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "leg2");
    assert_eq!(machine.session_id(), SESSION_ID);
    assert_eq!(machine.state(), HandoffState::LanFallback);

    // A stale ack from another session cannot move the machine.
    let stale = HandoffAck {
        session_id: SESSION_ID + 1,
        transport: HandoffTransport::Usb,
        accepted: true,
    };
    assert_eq!(
        machine.apply_ack(&stale),
        Err(HandoffError::SessionMismatch {
            expected: SESSION_ID,
            got: SESSION_ID + 1
        })
    );
    assert_eq!(machine.state(), HandoffState::LanFallback);

    // LAN drops -> idle; session id still preserved.
    let t = machine.lan_lost().expect("idle");
    assert_eq!(t.to, HandoffState::Idle);
    assert_eq!(machine.session_id(), SESSION_ID);
}

#[tokio::test]
async fn plaintext_tampered_and_replayed_frames_are_rejected_at_the_boundary() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let other_identity = KeyPair::generate();
    let client_keys = derive_keys(&client_identity, &device_identity.public().0, true).unwrap();
    let device_keys = derive_keys(&device_identity, &client_identity.public().0, false).unwrap();
    let stranger_keys = derive_keys(&other_identity, &client_identity.public().0, false).unwrap();

    let notification = NotificationMessage {
        id: 1,
        app_name: "Chat".into(),
        title: "T".into(),
        body: "B".into(),
        timestamp_ms: 1,
        supports_quick_reply: false,
        icon: None,
    };
    let sealed = seal_frame(
        openmirror_core::protocol::continuity::FRAME_TYPE_NOTIFICATION,
        0,
        STREAM_ID_NOTIFICATIONS,
        &device_keys.tx,
        &notification.encode().unwrap(),
    )
    .unwrap();

    // Plaintext on a data channel is not a valid envelope.
    assert!(parse_envelope(notification.encode().unwrap().as_slice()).is_err());
    assert!(parse_envelope(b"openmirror plaintext frame").is_err());

    // Decoder rejects an unsealed plaintext frame and recovers nothing.
    let mut decoder = EnvelopeDecoder::new();
    decoder.feed(&notification.encode().unwrap());
    assert!(decoder.next_frame().is_err());

    // Tampering the ciphertext fails authentication.
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    let envelope = parse_envelope(&tampered).expect("header intact");
    let mut guard = ReplayGuard::new();
    assert!(open_frame(
        &envelope,
        STREAM_ID_NOTIFICATIONS,
        &client_keys.rx,
        &mut guard
    )
    .is_err());

    // The right key opens it once; a replay is rejected by the replay guard.
    let envelope = parse_envelope(&sealed).unwrap();
    let mut guard = ReplayGuard::new();
    let opened = open_frame(
        &envelope,
        STREAM_ID_NOTIFICATIONS,
        &client_keys.rx,
        &mut guard,
    )
    .expect("authentic frame opens");
    assert_eq!(opened, notification.encode().unwrap());
    assert!(open_frame(
        &envelope,
        STREAM_ID_NOTIFICATIONS,
        &client_keys.rx,
        &mut guard
    )
    .is_err());

    // Wrong channel and wrong key fail closed.
    let mut guard = ReplayGuard::new();
    assert!(open_frame(&envelope, STREAM_ID_CLIPBOARD, &client_keys.rx, &mut guard).is_err());
    let mut guard = ReplayGuard::new();
    assert!(open_frame(
        &envelope,
        STREAM_ID_NOTIFICATIONS,
        &stranger_keys.rx,
        &mut guard
    )
    .is_err());
}
