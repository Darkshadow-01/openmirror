use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::discovery::pairing::PairingSession;
use openmirror_core::discovery::{LanEndpoint, Platform};
use openmirror_core::protocol::continuity::{
    AbrFeedback, AudioFrame, CapabilityNegotiation, FileChunk, FileHashHeader, FileResume,
    FileTransferHeader, HandoffAck, HandoffTransport, Heartbeat, NotificationMessage, QuickReply,
    VideoCapabilities, VideoCodecSupport, VideoSettings, ABR_MAX_RTT_US, CAPABILITY_AUDIO,
    CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER, CAPABILITY_NOTIFICATIONS,
    CAPABILITY_VIDEO, FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH,
    FRAME_TYPE_FILE_RESUME, FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HANDOFF_ACK,
    FRAME_TYPE_HEARTBEAT, FRAME_TYPE_VIDEO_SETTINGS, KNOWN_CAPABILITIES, PROTOCOL_VERSION,
    STREAM_ID_FILE_TRANSFER, STREAM_ID_INPUT_CONTROL, STREAM_ID_VIDEO, VIDEO_CODEC_H264,
    VIDEO_CODEC_H265,
};
use openmirror_core::protocol::control::{
    clipboard_text_sha256_hex, parse_clipboard_event, ControlEvent, DeviceControlAction,
    DeviceControlEvent, KeyAction, KeyEvent, ScrollEvent, TextEvent, TouchAction, TouchEvent,
    TouchPointer, TEXT_INPUT_MAX_BYTES,
};
use openmirror_core::protocol::frame::FrameType;
use openmirror_core::transport::file_transfer::{file_sha256, FileTransferSender};
use openmirror_core::transport::handoff::HandoffMachine;
use openmirror_core::transport::quic::{
    connect, IncomingFrame, QuicConfig, QuicServer, QuicTransport, QuicVideoFrame,
    LAN_VIDEO_MAX_DATA_BYTES, LAN_VIDEO_MAX_PAYLOAD_BYTES,
};
use openmirror_core::transport::Transport;
use tokio::sync::mpsc;

use super::lan_session::DISPLAY_NAME;
use super::*;
use crate::audio::AudioSink;
use crate::commands::input::{
    send_device_control_command, send_input_mode_command, send_key_command,
    send_key_with_meta_command, send_keycode_command, send_multi_touch_command,
    send_relative_mouse_command, send_rotate_command, send_scroll_command, send_text_command,
    send_touch_command, MultiTouchInput, MultiTouchPointerInput, TouchInput,
};
use crate::commands::{DatabaseState, SessionState};
use crate::controls::input::{map_keycode, map_touch_coords};
use crate::render::{compute_render_rect, VideoSink};

fn handoff_machine_promoting() -> StdMutex<HandoffMachine> {
    let mut machine = HandoffMachine::new(42);
    machine.lan_established();
    machine.usb_connected();
    StdMutex::new(machine)
}

#[test]
fn event_names_match_the_ui_contract() {
    assert_eq!(EVENT_TRANSPORT_HANDOFF, "transport:handoff");
    assert_eq!(EVENT_CLIPBOARD_REMOTE, "clipboard:remote");
    assert_eq!(EVENT_NOTIFICATION_RECEIVED, "notification:received");
    assert_eq!(EVENT_TRANSFER_UPDATE, "transfer:update");
}

#[test]
fn handoff_payload_serializes_to_the_contract_shape() {
    let payload = TransportHandoffPayload {
        serial: "MOCKUSB1".into(),
        transport: "lan".into(),
        handoff: "lan_fallback".into(),
        rtt_ms: None,
    };
    let json = serde_json::to_value(&payload).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "serial": "MOCKUSB1",
            "transport": "lan",
            "handoff": "lan_fallback"
        })
    );
    let with_rtt = TransportHandoffPayload {
        rtt_ms: Some(12),
        ..payload
    };
    assert_eq!(
        serde_json::to_value(with_rtt).unwrap()["rttMs"],
        serde_json::json!(12)
    );
}

#[test]
fn notification_and_clipboard_payloads_match_the_contract_shape() {
    let notification = NotificationReceivedPayload {
        id: 7,
        app_name: "Messages".into(),
        title: "Ann".into(),
        body: "hi".into(),
        timestamp: 1_700_000_000_000,
        supports_quick_reply: true,
    };
    assert_eq!(
        serde_json::to_value(&notification).unwrap(),
        serde_json::json!({
            "id": 7,
            "appName": "Messages",
            "title": "Ann",
            "body": "hi",
            "timestamp": 1_700_000_000_000u64,
            "supportsQuickReply": true
        })
    );
    let clipboard = ClipboardRemotePayload {
        text: "hello".into(),
    };
    assert_eq!(
        serde_json::to_value(&clipboard).unwrap(),
        serde_json::json!({ "text": "hello" })
    );
}

#[test]
fn clipboard_sync_requires_a_matching_sha256() {
    let text = "hello";
    let digest = clipboard_text_sha256_hex(text);
    assert!(validate_clipboard_sync(text, &digest).is_ok());
    assert!(validate_clipboard_sync(text, &digest.to_uppercase()).is_ok());
    assert!(validate_clipboard_sync("other", &digest).is_err());
    assert!(validate_clipboard_sync(text, "not-hex").is_err());
    assert!(validate_clipboard_sync("", &clipboard_text_sha256_hex("")).is_err());
}

#[test]
fn dispatch_decodes_remote_clipboard_and_drops_malformed_frames() {
    let continuity = ContinuityState::new();
    assert_eq!(
        dispatch_incoming(
            IncomingFrame {
                stream_id: STREAM_ID_CLIPBOARD,
                frame_type: FrameType::ControlEvent as u32,
                seq: 0,
                payload: bincode::serialize(&ControlEvent::Clipboard(
                    openmirror_core::protocol::control::ClipboardEvent { text: "clip".into() }
                ))
                .unwrap(),
            },
            &StdMutex::new(HandoffMachine::new(1)),
            "fp",
            &continuity,
        ),
        None,
        "clipboard is off by default"
    );
    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    let handoff = StdMutex::new(HandoffMachine::new(1));
    let event = ControlEvent::Clipboard(openmirror_core::protocol::control::ClipboardEvent {
        text: "clip".into(),
    });
    let payload = bincode::serialize(&event).unwrap();
    let frame = IncomingFrame {
        stream_id: STREAM_ID_CLIPBOARD,
        frame_type: FrameType::ControlEvent as u32,
        seq: 0,
        payload: payload.clone(),
    };
    let dispatched = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("clipboard");
    assert_eq!(
        dispatched,
        LanEvent::Clipboard(ClipboardRemotePayload {
            text: "clip".into()
        })
    );

    // Wrong channel: dropped.
    let wrong_channel = IncomingFrame {
        stream_id: STREAM_ID_HANDSHAKE,
        frame_type: FrameType::ControlEvent as u32,
        seq: 0,
        payload,
    };
    assert_eq!(
        dispatch_incoming(wrong_channel, &handoff, "fp", &continuity),
        None
    );

    // Truncated / garbage payload: fail closed.
    let garbage = IncomingFrame {
        stream_id: STREAM_ID_CLIPBOARD,
        frame_type: FrameType::ControlEvent as u32,
        seq: 0,
        payload: vec![1, 2, 3],
    };
    assert_eq!(
        dispatch_incoming(garbage, &handoff, "fp", &continuity),
        None
    );
}

#[test]
fn echo_loop_guard_drops_the_desktops_own_clipboard_payload() {
    let continuity = ContinuityState::new();
    let handoff = StdMutex::new(HandoffMachine::new(1));
    continuity.note_outgoing_clipboard("echo");
    let event = ControlEvent::Clipboard(openmirror_core::protocol::control::ClipboardEvent {
        text: "echo".into(),
    });
    let frame = IncomingFrame {
        stream_id: STREAM_ID_CLIPBOARD,
        frame_type: FrameType::ControlEvent as u32,
        seq: 0,
        payload: bincode::serialize(&event).unwrap(),
    };
    assert_eq!(dispatch_incoming(frame, &handoff, "fp", &continuity), None);
}

#[test]
fn dispatch_decodes_notifications_and_drops_invalid_ones() {
    let continuity = ContinuityState::new();
    let handoff = StdMutex::new(HandoffMachine::new(1));
    let notification = NotificationMessage {
        id: 9,
        app_name: "Messages".into(),
        title: "T".into(),
        body: "B".into(),
        timestamp_ms: 123,
        supports_quick_reply: true,
        icon: None,
    };
    let frame = IncomingFrame {
        stream_id: STREAM_ID_NOTIFICATIONS,
        frame_type: FRAME_TYPE_NOTIFICATION,
        seq: 0,
        payload: notification.encode().unwrap(),
    };
    assert_eq!(
        dispatch_incoming(
            IncomingFrame {
                stream_id: STREAM_ID_NOTIFICATIONS,
                frame_type: FRAME_TYPE_NOTIFICATION,
                seq: 0,
                payload: notification.encode().unwrap(),
            },
            &handoff,
            "fp",
            &continuity,
        ),
        None,
        "notifications are off by default"
    );
    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    let event = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("notification");
    assert_eq!(
        event,
        LanEvent::Notification(NotificationReceivedPayload {
            id: 9,
            app_name: "Messages".into(),
            title: "T".into(),
            body: "B".into(),
            timestamp: 123,
            supports_quick_reply: true,
        })
    );

    let malformed = IncomingFrame {
        stream_id: STREAM_ID_NOTIFICATIONS,
        frame_type: FRAME_TYPE_NOTIFICATION,
        seq: 0,
        payload: vec![0u8; 3],
    };
    assert_eq!(
        dispatch_incoming(malformed, &handoff, "fp", &continuity),
        None
    );
}

#[test]
fn handoff_ack_only_switches_transports_for_the_active_session() {
    let continuity = ContinuityState::new();
    let handoff = handoff_machine_promoting();
    let ack = HandoffAck {
        session_id: 42,
        transport: HandoffTransport::Usb,
        accepted: true,
    };
    let frame = IncomingFrame {
        stream_id: STREAM_ID_HANDSHAKE,
        frame_type: FRAME_TYPE_HANDOFF_ACK,
        seq: 0,
        payload: ack.encode().unwrap(),
    };
    let event = dispatch_incoming(frame, &handoff, "fp", &continuity).expect("handoff event");
    assert_eq!(
        event,
        LanEvent::Handoff(TransportHandoffPayload {
            serial: "fp".into(),
            transport: "usb".into(),
            handoff: "usb_active".into(),
            rtt_ms: None,
        })
    );
    assert_eq!(
        handoff.lock().unwrap().state(),
        openmirror_core::transport::handoff::HandoffState::UsbActive
    );
}

#[test]
fn stale_handoff_ack_is_rejected_and_keeps_state() {
    let continuity = ContinuityState::new();
    let handoff = handoff_machine_promoting();
    let ack = HandoffAck {
        session_id: 43,
        transport: HandoffTransport::Usb,
        accepted: true,
    };
    let frame = IncomingFrame {
        stream_id: STREAM_ID_HANDSHAKE,
        frame_type: FRAME_TYPE_HANDOFF_ACK,
        seq: 0,
        payload: ack.encode().unwrap(),
    };
    assert_eq!(dispatch_incoming(frame, &handoff, "fp", &continuity), None);
    assert_eq!(
        handoff.lock().unwrap().state(),
        openmirror_core::transport::handoff::HandoffState::PromotingUsb
    );
}

#[test]
fn usb_events_preserve_session_and_rekey() {
    let continuity = ContinuityState::new();
    let up = continuity.usb_connected("MOCKUSB1");
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].handoff, "usb_active");
    assert_eq!(up[0].transport, "usb");
    assert_eq!(up[0].serial, "MOCKUSB1");

    let down = continuity.usb_lost("MOCKUSB1", false);
    assert_eq!(down.len(), 1);
    assert_eq!(down[0].handoff, "idle");
    let session = continuity.handoff.lock().unwrap().session_id();
    let epoch = continuity.handoff.lock().unwrap().key_epoch();
    assert_eq!(epoch, 1);

    let again = continuity.usb_connected("MOCKUSB1");
    assert_eq!(again[0].handoff, "usb_active");
    let machine = continuity.handoff.lock().unwrap();
    assert_eq!(machine.session_id(), session);
    assert_eq!(machine.key_epoch(), epoch + 1);
}

#[test]
fn usb_promotion_rekeys_and_returns_to_lan_on_failure() {
    let continuity = ContinuityState::new();
    let fallback = continuity.establish_lan("fp").expect("lan_fallback");
    assert_eq!(fallback.handoff, "lan_fallback");
    assert_eq!(fallback.transport, "lan");
    let session = continuity.handoff.lock().unwrap().session_id();
    let epoch_lan = continuity.handoff.lock().unwrap().key_epoch();

    let promoting = continuity.usb_promoting("MOCKUSB1");
    assert_eq!(promoting.len(), 1);
    assert_eq!(promoting[0].handoff, "promoting_usb");
    assert_eq!(promoting[0].transport, "lan");
    assert_eq!(promoting[0].serial, "MOCKUSB1");
    let epoch_promoting = continuity.handoff.lock().unwrap().key_epoch();
    assert_eq!(epoch_promoting, epoch_lan + 1);

    // A failed USB promotion keeps the still-live LAN leg without a rekey.
    let failed = continuity.usb_promotion_failed("MOCKUSB1");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].handoff, "lan_fallback");
    assert_eq!(failed[0].transport, "lan");
    assert_eq!(failed[0].serial, "MOCKUSB1");
    assert_eq!(
        continuity.handoff.lock().unwrap().state(),
        openmirror_core::transport::handoff::HandoffState::LanFallback
    );
    assert_eq!(
        continuity.handoff.lock().unwrap().key_epoch(),
        epoch_promoting
    );

    // Retry: promoting opens a fresh USB probe leg and success rekeys again.
    let retry = continuity.usb_promoting("MOCKUSB1");
    assert_eq!(retry[0].handoff, "promoting_usb");
    let epoch_retry = continuity.handoff.lock().unwrap().key_epoch();
    assert_eq!(epoch_retry, epoch_promoting + 1);
    let promoted = continuity.usb_connected("MOCKUSB1");
    assert_eq!(promoted.len(), 1);
    assert_eq!(promoted[0].handoff, "usb_active");
    assert_eq!(promoted[0].transport, "usb");
    assert_eq!(
        continuity.handoff.lock().unwrap().key_epoch(),
        epoch_retry + 1
    );
    assert_eq!(continuity.handoff.lock().unwrap().session_id(), session);
}

#[tokio::test]
async fn no_lan_session_rejects_clipboard_and_notification_reply() {
    let continuity = ContinuityState::new();
    assert!(continuity.send_clipboard("hi".into()).await.is_err());
    assert!(continuity
        .send_notification_reply(1, "ok".into())
        .await
        .is_err());
    assert!(continuity.confirm_sas().await.is_ok());
}

#[tokio::test]
async fn send_file_rejects_bad_ids_and_names_and_queues_offline() {
    let continuity = ContinuityState::new();
    let digest = file_sha256(b"hi");
    assert!(continuity
        .send_file("ui-denied".into(), "a.txt".into(), b"hi".to_vec(), digest)
        .await
        .is_err());
    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    assert!(continuity
        .send_file(String::new(), "a.txt".into(), b"hi".to_vec(), digest)
        .await
        .is_err());
    assert!(continuity
        .send_file("ui-1".into(), "../evil".into(), b"hi".to_vec(), digest)
        .await
        .is_err());
    // No LAN session yet: a valid file queues instead of failing.
    continuity
        .send_file("ui-queued".into(), "a.txt".into(), b"hi".to_vec(), digest)
        .await
        .expect("offline file queues");
}

#[tokio::test]
async fn notification_reply_rejects_empty_text_before_any_transport() {
    let continuity = ContinuityState::new();
    assert!(continuity
        .send_notification_reply(1, String::new())
        .await
        .is_err());
}

struct Device {
    transport: QuicTransport,
    sas: String,
}

async fn loopback() -> (QuicTransport, Device) {
    loopback_with_capabilities(DESKTOP_LAN_CAPABILITIES).await
}

async fn loopback_with_capabilities(capabilities: u32) -> (QuicTransport, Device) {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity.clone(), "phone");
    device_config.expected_peer = Some(client_identity.public().0);
    device_config.capabilities = capabilities;
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();
    let mut client_config = QuicConfig::new(client_identity, "desktop");
    client_config.expected_peer = Some(device_identity.public().0);
    client_config.capabilities = capabilities;
    let accept = tokio::spawn(async move { server.accept().await });
    let client = tokio::time::timeout(Duration::from_secs(5), connect(addr, client_config))
        .await
        .expect("connect timeout")
        .expect("connect");
    let device = tokio::time::timeout(Duration::from_secs(5), accept)
        .await
        .expect("accept timeout")
        .expect("accept task")
        .expect("device accept");
    let sas = device.sas().to_string();
    (
        client,
        Device {
            transport: device,
            sas,
        },
    )
}

async fn next_data_frame(transport: &mut QuicTransport) -> IncomingFrame {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), transport.recv())
            .await
            .expect("recv timeout")
            .expect("recv");
        if frame.stream_id == STREAM_ID_HANDSHAKE && frame.frame_type == FRAME_TYPE_HEARTBEAT {
            continue;
        }
        return frame;
    }
}

async fn read_file_header(transport: &mut QuicTransport) -> FileTransferHeader {
    let frame = next_data_frame(transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_FILE_TRANSFER);
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_TRANSFER_HEADER);
    FileTransferHeader::decode(&frame.payload).unwrap()
}

async fn next_file_chunk(transport: &mut QuicTransport) -> FileChunk {
    let frame = next_data_frame(transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_FILE_TRANSFER);
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_CHUNK);
    FileChunk::decode(&frame.payload).unwrap()
}

async fn next_transfer_event(rx: &mut mpsc::Receiver<LanEvent>) -> TransferUpdatePayload {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if let LanEvent::Transfer(payload) = event {
            return payload;
        }
    }
}

async fn wait_transfer_status(
    rx: &mut mpsc::Receiver<LanEvent>,
    status: &str,
) -> TransferUpdatePayload {
    loop {
        let payload = next_transfer_event(rx).await;
        if payload.status == status {
            return payload;
        }
    }
}

fn pair_session(client: &QuicTransport) -> PairingSession {
    let local = KeyPair::generate();
    let peer =
        openmirror_core::crypto::keypair::PublicKey::from_slice(&client.peer_identity()).unwrap();
    PairingSession::begin(
        LanEndpoint {
            fingerprint_hex: "0011223344556677".into(),
            label: "phone".into(),
            platform: Platform::Android,
            capabilities: DESKTOP_LAN_CAPABILITIES,
            host: "127.0.0.1".into(),
            port: 7200,
        },
        local.public(),
        peer,
    )
    .unwrap()
}

async fn test_db_state() -> (tempfile::TempDir, Arc<DatabaseState>) {
    let dir = tempfile::tempdir().unwrap();
    let db = openmirror_core::storage::Database::new(dir.path().join("test.db")).unwrap();
    let state = Arc::new(DatabaseState::new());
    *state.db.lock().await = Some(db);
    (dir, state)
}

#[tokio::test]
async fn loopback_clipboard_and_notifications_flow_through_the_runtime() {
    let (client, mut device) = loopback().await;
    assert_eq!(client.sas(), device.sas);
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    // Desktop -> device clipboard (encrypted, sealed on channel 4).
    continuity
        .send_clipboard("out".into())
        .await
        .expect("send clipboard");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_CLIPBOARD);
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "out");

    // Device -> desktop notification.
    device
        .transport
        .send_notification(&NotificationMessage {
            id: 77,
            app_name: "Chat".into(),
            title: "Hi".into(),
            body: "there".into(),
            timestamp_ms: 5,
            supports_quick_reply: true,
            icon: None,
        })
        .await
        .expect("device send notification");
    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("event timeout")
        .expect("event");
    match event {
        LanEvent::Notification(payload) => {
            assert_eq!(payload.id, 77);
            assert_eq!(payload.app_name, "Chat");
            assert!(payload.supports_quick_reply);
        }
        other => panic!("unexpected event: {other:?}"),
    }

    // Quick reply travels back on the notifications channel.
    continuity
        .send_notification_reply(77, "on my way".into())
        .await
        .expect("reply");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_NOTIFICATIONS);
    let reply = QuickReply::decode(&frame.payload).unwrap();
    assert_eq!(reply.notification_id, 77);
    assert_eq!(reply.text, "on my way");

    continuity.stop_lan().await;
}

#[tokio::test]
async fn first_pairing_stays_locked_until_sas_is_confirmed() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity, "phone");
    // The device already trusts the desktop; the desktop first-pairs.
    device_config.expected_peer = Some(client_identity.public().0);
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();
    let mut client_config = QuicConfig::new(client_identity, "desktop");
    client_config.capabilities = DESKTOP_LAN_CAPABILITIES;
    let accept = tokio::spawn(async move { server.accept().await });
    let client = connect(addr, client_config).await.expect("client connect");
    let mut device = accept.await.unwrap().unwrap();
    assert!(client.is_first_pairing());

    // Unconfirmed: every data channel is locked (clipboard, quick reply, file).
    let before = client.send_clipboard("blocked").await;
    assert!(before.is_err());

    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    assert!(continuity.send_clipboard("blocked".into()).await.is_err());
    assert!(continuity
        .send_notification_reply(1, "blocked".into())
        .await
        .is_err());
    // Control is transport-gated too, even if the UI SAS flag were bypassed.
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;
    assert!(
        send_key_command("KeyA".into(), "down".into(), &state, &continuity)
            .await
            .is_err()
    );
    // File sends queue while locked but nothing leaves until SAS is confirmed.
    let digest = file_sha256(b"blocked");
    continuity
        .send_file(
            "ui-blocked".into(),
            "a.txt".into(),
            b"blocked".to_vec(),
            digest,
        )
        .await
        .expect("queue while locked");
    assert!(
        tokio::time::timeout(Duration::from_millis(200), next_data_frame(&mut device))
            .await
            .is_err(),
        "locked pairing must not send queued file frames"
    );
    continuity.cancel_transfer("ui-blocked");
    continuity.confirm_sas().await.expect("confirm_sas unlocks");
    continuity
        .send_clipboard("unlocked".into())
        .await
        .expect("send");
    let frame = next_data_frame(&mut device).await;
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "unlocked");
    send_keycode_command(4, "down".into(), &state, &continuity)
        .await
        .expect("control after confirm_sas");
    let frame = next_data_frame(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_INPUT_CONTROL);
    assert_eq!(frame.frame_type, FrameType::ControlEvent as u32);
    match bincode::deserialize::<ControlEvent>(&frame.payload).unwrap() {
        ControlEvent::Key(event) => {
            assert_eq!(event.keycode, 4);
            assert_eq!(event.action, KeyAction::Down);
            assert_eq!(event.character, None);
            assert_eq!(event.modifiers, 0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    continuity.stop_lan().await;
}

#[tokio::test]
async fn negotiated_capabilities_are_the_desktop_intersection() {
    // Never advertise channels the desktop runtime cannot handle.
    assert_eq!(
        DESKTOP_LAN_CAPABILITIES & !openmirror_core::protocol::continuity::KNOWN_CAPABILITIES,
        0
    );
    assert_eq!(
        DESKTOP_LAN_CAPABILITIES & CAPABILITY_VIDEO != 0,
        cfg!(feature = "ffmpeg")
    );
    let negotiation = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities: DESKTOP_LAN_CAPABILITIES,
        display_name: DISPLAY_NAME.into(),
    };
    assert!(negotiation.validate().is_ok());

    // New devices default to screen + control only, and video is not
    // advertised until a decode/render sink is attached.
    let continuity = ContinuityState::new();
    let without_video = DESKTOP_LAN_CAPABILITIES & !CAPABILITY_VIDEO;
    assert_eq!(continuity.lan_capabilities(), CAPABILITY_CONTROL);
    assert_eq!(
        continuity.lan_capabilities_for_permissions(DEFAULT_DEVICE_PERMISSIONS),
        CAPABILITY_CONTROL
    );
    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    assert_eq!(continuity.lan_capabilities(), without_video);
    let (client, _device) = loopback_with_capabilities(without_video).await;
    assert_eq!(client.capabilities(), without_video);
    assert_ne!(without_video & CAPABILITY_CONTROL, 0);
    let error = client
        .send_video(&QuicVideoFrame {
            seq: 0,
            timestamp_us: 0,
            codec: VIDEO_CODEC_H264,
            is_keyframe: true,
            width: 2,
            height: 2,
            data: vec![1, 2, 3, 4],
        })
        .await;
    assert!(error.is_err());
}

#[derive(Default)]
struct RecordingSink {
    samples: StdMutex<Vec<f32>>,
    device: StdMutex<String>,
}

impl AudioSink for RecordingSink {
    fn play(&self, samples: &[f32]) {
        self.samples
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(samples);
    }

    fn set_device(&self, device: &str) -> Result<(), String> {
        *self.device.lock().unwrap_or_else(|e| e.into_inner()) = device.to_string();
        Ok(())
    }

    fn list_devices(&self) -> Vec<crate::audio::AudioOutputDevice> {
        vec![crate::audio::AudioOutputDevice {
            name: "Loopback Output".into(),
            is_default: true,
        }]
    }
}

fn opus_frame(seq: u64) -> AudioFrame {
    AudioFrame {
        seq,
        timestamp_us: seq * 20_000,
        sample_rate_hz: openmirror_core::protocol::continuity::AUDIO_OPUS_SAMPLE_RATE_HZ,
        channels: 1,
        opus: openmirror_core::audio::decoder::OPUS_MONO_20MS_FIXTURE.to_vec(),
    }
}

#[tokio::test]
async fn loopback_audio_plays_encrypted_opus_only_when_forwarding_is_enabled() {
    let (client, device) = loopback().await;
    let sink = Arc::new(RecordingSink::default());
    let continuity = Arc::new(ContinuityState::with_audio_sink(sink.clone()));
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    // Forwarding defaults off: valid encrypted frames decode but stay silent.
    for seq in 0..3 {
        device
            .transport
            .send_audio(&opus_frame(seq))
            .await
            .expect("send audio");
    }
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(sink.samples.lock().unwrap().is_empty());

    // Enabling live forwarding unlocks playback (60 ms jitter prefill + decode).
    let values = openmirror_core::storage::settings::AppSettingsValues {
        audio_forwarding: true,
        ..Default::default()
    };
    continuity
        .audio()
        .apply_settings(&values)
        .expect("apply settings");
    for seq in 10..13 {
        device
            .transport
            .send_audio(&opus_frame(seq))
            .await
            .expect("send audio");
    }
    let expected = 3 * openmirror_core::audio::PCM_SAMPLES_PER_FRAME * 2;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        if sink.samples.lock().unwrap().len() >= expected {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "decoded PCM never reached output"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    {
        let samples = sink.samples.lock().unwrap();
        assert_eq!(samples.len() % 2, 0);
        assert!(samples.iter().any(|s| s.abs() > 0.001));
    }
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_desktop_sends_chunked_verified_file_with_progress() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let data = b"hello openmirror file".to_vec();
    let digest = file_sha256(&data);
    continuity
        .send_file(
            "ui-transfer".into(),
            "note.txt".into(),
            data.clone(),
            digest,
        )
        .await
        .expect("send file");

    let header_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(header_frame.stream_id, STREAM_ID_FILE_TRANSFER);
    assert_eq!(header_frame.frame_type, FRAME_TYPE_FILE_TRANSFER_HEADER);
    let header = FileTransferHeader::decode(&header_frame.payload).unwrap();
    assert_eq!(header.file_name, "note.txt");
    assert_eq!(header.total_size, data.len() as u64);
    assert_eq!(header.sha256, digest);
    assert_eq!(header.resume_offset, 0);
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 0,
        })
        .await
        .unwrap();

    let chunk_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(chunk_frame.frame_type, FRAME_TYPE_FILE_CHUNK);
    let chunk = FileChunk::decode(&chunk_frame.payload).unwrap();
    assert_eq!(chunk.offset, 0);
    assert_eq!(chunk.data, data);

    let hash_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(hash_frame.frame_type, FRAME_TYPE_FILE_HASH);
    let hash = FileHashHeader::decode(&hash_frame.payload).unwrap();
    assert_eq!(hash.offset, data.len() as u64);
    assert_eq!(hash.sha256, digest);

    let mut statuses = Vec::new();
    while let Ok(event) = event_rx.try_recv() {
        if let LanEvent::Transfer(payload) = event {
            statuses.push((payload.status, payload.transferred));
        }
    }
    assert!(statuses.contains(&("transferring".to_string(), 0)));
    assert!(statuses.contains(&("transferring".to_string(), data.len() as u64)));
    assert!(statuses.contains(&("completed".to_string(), data.len() as u64)));

    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_heartbeat_reply_and_abr_feedback_respect_bitrate_ceiling() {
    let (client, mut device) = loopback().await;
    let sink = Arc::new(RecordingSink::default());
    let continuity = Arc::new(ContinuityState::with_audio_sink(sink));
    let mut values = openmirror_core::storage::settings::AppSettingsValues {
        audio_forwarding: true,
        audio_volume: 100,
        max_bitrate_kbps: 4_000,
        ..Default::default()
    };
    continuity
        .audio()
        .apply_settings(&values)
        .expect("apply settings");
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    // The runtime sends a heartbeat request; answering it closes the RTT leg.
    let request = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let frame = device.transport.recv().await.expect("device recv");
            if frame.stream_id == STREAM_ID_HANDSHAKE && frame.frame_type == FRAME_TYPE_HEARTBEAT {
                let heartbeat = Heartbeat::decode(&frame.payload).expect("heartbeat");
                if heartbeat.reply_to.is_none() {
                    return heartbeat;
                }
            }
        }
    })
    .await
    .expect("heartbeat timeout");
    device
        .transport
        .send_heartbeat_reply(request.seq)
        .await
        .expect("heartbeat reply");

    // Five decoded/played 20 ms frames trigger one ABR feedback sample.
    for seq in 0..5 {
        device
            .transport
            .send_audio(&opus_frame(seq))
            .await
            .expect("send audio");
    }
    let feedback = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let frame = device.transport.recv().await.expect("device recv");
            if frame.frame_type == FRAME_TYPE_ABR_FEEDBACK {
                return AbrFeedback::decode(&frame.payload).expect("feedback decode");
            }
        }
    })
    .await
    .expect("ABR feedback timeout");
    assert_eq!(feedback.seq, 0);
    assert!(
        (openmirror_core::protocol::continuity::ABR_MIN_BITRATE_KBPS..=4_000)
            .contains(&feedback.target_bitrate_kbps),
        "target {} exceeded ceiling",
        feedback.target_bitrate_kbps
    );
    assert!(feedback.rtt_us <= ABR_MAX_RTT_US);

    // Changing the persisted ceiling live clamps the next emitted target.
    values.max_bitrate_kbps = 2_500;
    continuity
        .audio()
        .apply_settings(&values)
        .expect("apply lowered ceiling");
    for seq in 5..10 {
        device
            .transport
            .send_audio(&opus_frame(seq))
            .await
            .expect("send audio");
    }
    let lowered = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let frame = device.transport.recv().await.expect("device recv");
            if frame.frame_type == FRAME_TYPE_ABR_FEEDBACK {
                return AbrFeedback::decode(&frame.payload).expect("feedback decode");
            }
        }
    })
    .await
    .expect("ABR feedback timeout after ceiling change");
    assert_eq!(lowered.seq, feedback.seq + 1);
    assert!(
        (openmirror_core::protocol::continuity::ABR_MIN_BITRATE_KBPS..=2_500)
            .contains(&lowered.target_bitrate_kbps),
        "lowered target {} exceeded new ceiling",
        lowered.target_bitrate_kbps
    );
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_cancelled_file_transfer_stops_between_chunks() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    // Cancelled before it starts: the queued file is dropped silently.
    continuity.cancel_transfer("ui-cancel");
    let data = b"cancel me".to_vec();
    continuity
        .send_file(
            "ui-cancel".into(),
            "cancel.txt".into(),
            data.clone(),
            file_sha256(&data),
        )
        .await
        .expect("queue cancelled file");
    assert!(
        tokio::time::timeout(
            Duration::from_millis(300),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "cancelled queued file must never send a header"
    );

    // Cancelled mid-transfer: the sender stops before the next chunk.
    let big = vec![7u8; 600_000];
    continuity
        .send_file(
            "ui-mid".into(),
            "mid.bin".into(),
            big.clone(),
            file_sha256(&big),
        )
        .await
        .expect("queue big file");
    let header = read_file_header(&mut device.transport).await;
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 0,
        })
        .await
        .unwrap();
    let first = next_file_chunk(&mut device.transport).await;
    assert_eq!(first.offset, 0);
    continuity.cancel_transfer("ui-mid");
    let cancelled = wait_transfer_status(&mut event_rx, "cancelled").await;
    assert_eq!(cancelled.id, "ui-mid");
    assert_eq!(cancelled.transferred, first.data.len() as u64);
    assert!(
        tokio::time::timeout(
            Duration::from_millis(300),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "cancelled transfer must not send further frames"
    );
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_desktop_receives_verified_file_and_writes_final_path() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let dir = tempfile::tempdir().unwrap();
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(dir.path().to_path_buf());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let data = b"incoming bytes".to_vec();
    let digest = file_sha256(&data);
    let transfer_id = 9u64;
    let sender = FileTransferSender::new(
        transfer_id,
        "incoming.txt",
        data.clone(),
        Some(4),
        Some(digest),
    )
    .unwrap();
    device
        .transport
        .send_file_header(&sender.header(0).unwrap())
        .await
        .unwrap();
    let resume_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(resume_frame.stream_id, STREAM_ID_FILE_TRANSFER);
    assert_eq!(resume_frame.frame_type, FRAME_TYPE_FILE_RESUME);
    let resume = FileResume::decode(&resume_frame.payload).unwrap();
    assert_eq!(resume.transfer_id, transfer_id);
    assert_eq!(resume.next_offset, 0);

    let mut offset = 0;
    while let Some(chunk) = sender.chunk_at(offset) {
        device.transport.send_file_chunk(&chunk).await.unwrap();
        offset += chunk.data.len() as u64;
    }
    device
        .transport
        .send_file_hash(&sender.hash_at(offset).unwrap())
        .await
        .unwrap();

    let completed = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if let LanEvent::Transfer(payload) = event {
            if payload.status == "completed" {
                break payload;
            }
        }
    };
    assert_eq!(completed.id, "recv-9");
    assert_eq!(completed.name, "incoming.txt");
    assert_eq!(completed.transferred, data.len() as u64);
    let path = completed.path.expect("final path");
    assert_eq!(std::fs::read(path).unwrap(), data);
    assert!(!dir.path().join("incoming.txt.part").exists());
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_runtime_drops_duplicate_clipboard_and_echo_loops() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    device.transport.send_clipboard("dup").await.unwrap();
    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(
        event,
        LanEvent::Clipboard(ClipboardRemotePayload { text: "dup".into() })
    );
    // Duplicate remote clipboard payload: dropped before emitting again.
    device.transport.send_clipboard("dup").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(300), event_rx.recv())
            .await
            .is_err(),
        "duplicate clipboard must not be emitted twice"
    );

    device.transport.send_clipboard("fresh").await.unwrap();
    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(
        event,
        LanEvent::Clipboard(ClipboardRemotePayload {
            text: "fresh".into()
        })
    );

    // Desktop outgoing clipboard echoed back by the device: dropped.
    continuity
        .send_clipboard("out".into())
        .await
        .expect("send clipboard");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "out");

    device.transport.send_clipboard("out").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(300), event_rx.recv())
            .await
            .is_err(),
        "echo of our own clipboard must not be emitted"
    );
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_runtime_rejects_tampered_incoming_file_and_removes_partial() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let dir = tempfile::tempdir().unwrap();
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(dir.path().to_path_buf());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let original = b"original payload".to_vec();
    let mut tampered = original.clone();
    tampered[0] ^= 0xff;
    let sender = FileTransferSender::new(
        11,
        "bad.txt",
        original.clone(),
        None,
        Some(file_sha256(&original)),
    )
    .unwrap();

    device
        .transport
        .send_file_header(&sender.header(0).unwrap())
        .await
        .unwrap();
    let resume = next_data_frame(&mut device.transport).await;
    assert_eq!(resume.frame_type, FRAME_TYPE_FILE_RESUME);
    device
        .transport
        .send_file_chunk(&FileChunk {
            transfer_id: 11,
            offset: 0,
            data: tampered,
        })
        .await
        .unwrap();
    // Sender's original prefix hash no longer matches the tampered bytes.
    device
        .transport
        .send_file_hash(&sender.hash_at(original.len() as u64).unwrap())
        .await
        .unwrap();

    let error = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if let LanEvent::Transfer(payload) = event {
            if payload.status == "error" {
                break payload;
            }
        }
    };
    assert_eq!(error.id, "recv-11");
    assert!(error
        .error
        .unwrap_or_default()
        .contains("file hash verification failed"));
    assert!(!dir.path().join("bad.txt").exists());
    assert!(!dir.path().join("bad.txt.part").exists());
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_runtime_rejects_oversized_incoming_file_payloads() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let dir = tempfile::tempdir().unwrap();
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(dir.path().to_path_buf());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let oversized = FileTransferHeader {
        transfer_id: 21,
        file_name: "huge.bin".into(),
        total_size: openmirror_core::transport::file_transfer::FILE_TRANSFER_MAX_BYTES + 1,
        chunk_size: openmirror_core::protocol::continuity::FILE_CHUNK_DEFAULT_BYTES as u32,
        resume_offset: 0,
        sha256: [0; 32],
    };
    device.transport.send_file_header(&oversized).await.unwrap();
    let error = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if let LanEvent::Transfer(payload) = event {
            if payload.status == "error" {
                break payload;
            }
        }
    };
    assert_eq!(error.id, "recv-21");
    assert!(error
        .error
        .unwrap_or_default()
        .contains("maximum transfer size"));
    assert!(!dir.path().join("huge.bin.part").exists());

    // Chunk larger than the header's negotiated chunk_size is rejected.
    let header = FileTransferHeader {
        transfer_id: 22,
        file_name: "over-chunk.bin".into(),
        total_size: 4,
        chunk_size: 4,
        resume_offset: 0,
        sha256: file_sha256(b"abcd"),
    };
    device.transport.send_file_header(&header).await.unwrap();
    let _resume = next_data_frame(&mut device.transport).await;
    device
        .transport
        .send_file_chunk(&FileChunk {
            transfer_id: 22,
            offset: 0,
            data: vec![0; 10],
        })
        .await
        .unwrap();
    let error = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
            .await
            .expect("event timeout")
            .expect("event");
        if let LanEvent::Transfer(payload) = event {
            if payload.status == "error" {
                break payload;
            }
        }
    };
    assert_eq!(error.id, "recv-22");
    assert!(error
        .error
        .unwrap_or_default()
        .contains("exceeds negotiated chunk_size"));
    assert!(!dir.path().join("over-chunk.bin.part").exists());
    continuity.stop_lan().await;
}

#[tokio::test]
async fn loopback_unplug_during_mirror_falls_back_to_lan_then_reports_idle() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let up = continuity.usb_connected("MOCKUSB1");
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].handoff, "usb_active");

    // Unplug USB while mirroring: the live LAN leg takes over unchanged.
    let down = continuity.usb_lost("MOCKUSB1", true);
    assert_eq!(down.len(), 1);
    assert_eq!(down[0].transport, "lan");
    assert_eq!(down[0].handoff, "lan_fallback");
    continuity
        .send_clipboard("still here".into())
        .await
        .expect("LAN fallback stays live");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "still here");

    // Then the LAN leg drops too: runtime emits handoff idle.
    device.transport.disconnect();
    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("event timeout")
        .expect("event");
    match event {
        LanEvent::Handoff(payload) => {
            assert_eq!(payload.handoff, "idle");
            assert_eq!(payload.transport, "lan");
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
fn failed_promotion_after_lan_loss_surfaces_idle_not_fake_fallback() {
    let continuity = ContinuityState::new();
    let session = continuity.handoff.lock().unwrap().session_id();
    continuity.establish_lan("fp").expect("lan_fallback");
    assert_eq!(
        continuity.usb_promoting("MOCKUSB1")[0].handoff,
        "promoting_usb"
    );
    let failed = continuity.usb_promotion_failed("MOCKUSB1");
    assert_eq!(failed[0].handoff, "lan_fallback");
    // The LAN leg died while the USB probe was in flight; the caller checks
    // liveness (here simulated false) and drops to idle promptly.
    let idle = continuity.lan_lost("MOCKUSB1");
    assert_eq!(idle.len(), 1);
    assert_eq!(idle[0].handoff, "idle");
    assert_eq!(idle[0].transport, "lan");
    assert_eq!(continuity.handoff.lock().unwrap().session_id(), session);
}

#[tokio::test]
async fn loopback_saved_trusted_endpoint_connect_then_usb_loss_falls_back() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity.clone(), "phone");
    device_config.expected_peer = Some(client_identity.public().0);
    device_config.capabilities = DESKTOP_LAN_CAPABILITIES;
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).unwrap();
    let addr = server.local_addr().unwrap();
    let accept = tokio::spawn(async move { server.accept().await });
    let fingerprint = openmirror_core::discovery::discovery_fingerprint(&device_identity.public());
    let endpoint = LanEndpoint {
        fingerprint_hex: fingerprint.clone(),
        label: "phone".into(),
        platform: Platform::Android,
        capabilities: DESKTOP_LAN_CAPABILITIES,
        host: "127.0.0.1".into(),
        port: addr.port(),
    };

    let (client, peer_key) = super::lan_session::connect_saved_endpoint(
        &client_identity,
        &endpoint,
        device_identity.public().0,
        DESKTOP_LAN_CAPABILITIES,
    )
    .await
    .expect("trusted saved endpoint connects");
    let mut device_transport = tokio::time::timeout(Duration::from_secs(5), accept)
        .await
        .expect("accept timeout")
        .expect("accept task")
        .expect("device accept");
    assert_eq!(
        openmirror_core::discovery::discovery_fingerprint(&peer_key),
        endpoint.fingerprint_hex
    );

    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, fingerprint, event_tx)
        .await;
    assert_eq!(
        continuity.usb_connected("MOCKUSB1")[0].handoff,
        "usb_active"
    );
    let epoch_usb = continuity.handoff.lock().unwrap().key_epoch();

    // USB unplug reconnects the saved LAN leg without dropping the session.
    let down = continuity.usb_lost("MOCKUSB1", continuity.has_live_lan().await);
    assert_eq!(down[0].handoff, "lan_fallback");
    assert_eq!(down[0].transport, "lan");
    assert_eq!(
        continuity.handoff.lock().unwrap().key_epoch(),
        epoch_usb + 1
    );
    continuity
        .send_clipboard("reconnected LAN".into())
        .await
        .expect("fallback LAN leg carries clipboard");
    let frame = next_data_frame(&mut device_transport).await;
    assert_eq!(
        parse_clipboard_event(&frame.payload).unwrap(),
        "reconnected LAN"
    );

    device_transport.disconnect();
    let idle = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let LanEvent::Handoff(payload) = event_rx.recv().await.expect("event") {
                if payload.handoff == "idle" {
                    return payload;
                }
            }
        }
    })
    .await
    .expect("LAN loss surfaces promptly");
    assert_eq!(idle.transport, "lan");
}

#[tokio::test]
async fn loopback_failed_usb_promotion_keeps_lan_and_rekeys_after_success() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    assert!(continuity.has_live_lan().await);
    let established = continuity.establish_lan("fp").expect("lan_fallback");
    assert_eq!(established.handoff, "lan_fallback");
    let session = continuity.handoff.lock().unwrap().session_id();

    // USB reconnect attempts promotion; failure returns to the live LAN leg.
    assert_eq!(
        continuity.usb_promoting("MOCKUSB1")[0].handoff,
        "promoting_usb"
    );
    let failed = continuity.usb_promotion_failed("MOCKUSB1");
    assert_eq!(failed[0].handoff, "lan_fallback");
    assert_eq!(failed[0].transport, "lan");
    assert!(continuity.has_live_lan().await);
    continuity
        .send_clipboard("lan survives failed promotion".into())
        .await
        .expect("LAN remains live after failed promotion");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(
        parse_clipboard_event(&frame.payload).unwrap(),
        "lan survives failed promotion"
    );

    // Successful retry rekeys with a fresh epoch into usb_active, then a USB
    // unplug falls back to the still-live LAN leg with another fresh epoch.
    let epoch_before = continuity.handoff.lock().unwrap().key_epoch();
    assert_eq!(
        continuity.usb_promoting("MOCKUSB1")[0].handoff,
        "promoting_usb"
    );
    let promoted = continuity.usb_connected("MOCKUSB1");
    assert_eq!(promoted[0].handoff, "usb_active");
    assert_eq!(promoted[0].transport, "usb");
    let epoch_usb = continuity.handoff.lock().unwrap().key_epoch();
    assert!(epoch_usb > epoch_before + 1);
    assert_eq!(continuity.handoff.lock().unwrap().session_id(), session);

    let down = continuity.usb_lost("MOCKUSB1", true);
    assert_eq!(down[0].handoff, "lan_fallback");
    assert_eq!(down[0].transport, "lan");
    assert_eq!(
        continuity.handoff.lock().unwrap().key_epoch(),
        epoch_usb + 1
    );
    continuity
        .send_clipboard("still mirroring over LAN".into())
        .await
        .expect("unplug fallback keeps the live LAN leg");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(
        parse_clipboard_event(&frame.payload).unwrap(),
        "still mirroring over LAN"
    );

    // LAN failure surfaces promptly as handoff idle and clears liveness.
    device.transport.disconnect();
    let event = tokio::time::timeout(Duration::from_secs(2), event_rx.recv())
        .await
        .expect("LAN loss must surface promptly")
        .expect("event");
    match event {
        LanEvent::Handoff(payload) => {
            assert_eq!(payload.handoff, "idle");
            assert_eq!(payload.transport, "lan");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(!continuity.has_live_lan().await);
}

#[tokio::test]
async fn queued_file_transfer_starts_when_a_lan_session_installs() {
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    let data = b"queued while offline".to_vec();
    let digest = file_sha256(&data);
    continuity
        .send_file(
            "ui-queued".into(),
            "queued.txt".into(),
            data.clone(),
            digest,
        )
        .await
        .expect("queue offline file");

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let header = read_file_header(&mut device.transport).await;
    assert_eq!(header.file_name, "queued.txt");
    assert_eq!(header.resume_offset, 0);
    assert_eq!(header.sha256, digest);
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 0,
        })
        .await
        .unwrap();
    let chunk = next_file_chunk(&mut device.transport).await;
    assert_eq!(chunk.data, data);
    let hash_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(hash_frame.frame_type, FRAME_TYPE_FILE_HASH);
    let hash = FileHashHeader::decode(&hash_frame.payload).unwrap();
    assert_eq!(hash.offset, data.len() as u64);
    assert_eq!(hash.sha256, digest);

    let completed = wait_transfer_status(&mut event_rx, "completed").await;
    assert_eq!(completed.id, "ui-queued");
    assert_eq!(completed.transferred, data.len() as u64);
    continuity.stop_lan().await;
}

#[tokio::test]
async fn outgoing_transfer_resumes_from_peer_acknowledged_offset() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let data = b"0123456789".to_vec();
    let digest = file_sha256(&data);
    continuity
        .send_file(
            "ui-resume".into(),
            "resume.bin".into(),
            data.clone(),
            digest,
        )
        .await
        .unwrap();

    let header = read_file_header(&mut device.transport).await;
    assert_eq!(header.resume_offset, 0);
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 4,
        })
        .await
        .unwrap();
    let chunk = next_file_chunk(&mut device.transport).await;
    assert_eq!(chunk.offset, 4);
    assert_eq!(chunk.data, data[4..]);
    let hash_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(hash_frame.frame_type, FRAME_TYPE_FILE_HASH);
    let hash = FileHashHeader::decode(&hash_frame.payload).unwrap();
    assert_eq!(hash.offset, data.len() as u64);
    assert_eq!(hash.sha256, digest);

    let completed = wait_transfer_status(&mut event_rx, "completed").await;
    assert_eq!(completed.id, "ui-resume");
    assert_eq!(completed.transferred, data.len() as u64);
    continuity.stop_lan().await;
}

fn patterned_file(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

async fn collect_remaining_frames(
    transport: &mut QuicTransport,
    mut assembled: Vec<u8>,
) -> (Vec<u8>, FileHashHeader) {
    loop {
        let frame = next_data_frame(transport).await;
        match frame.frame_type {
            FRAME_TYPE_FILE_CHUNK => {
                let chunk = FileChunk::decode(&frame.payload).unwrap();
                let start = chunk.offset as usize;
                assembled[start..start + chunk.data.len()].copy_from_slice(&chunk.data);
            }
            FRAME_TYPE_FILE_HASH => {
                let hash = FileHashHeader::decode(&frame.payload).unwrap();
                return (assembled, hash);
            }
            other => panic!("unexpected file frame: {other}"),
        }
    }
}

#[tokio::test]
async fn interrupted_transfer_resumes_after_reconnect() {
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(128);
    let data = patterned_file(600_000);
    let digest = file_sha256(&data);

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx.clone())
        .await;
    continuity
        .send_file("ui-resume".into(), "big.bin".into(), data.clone(), digest)
        .await
        .unwrap();
    let header = read_file_header(&mut device.transport).await;
    assert_eq!(header.resume_offset, 0);
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 0,
        })
        .await
        .unwrap();
    let first = next_file_chunk(&mut device.transport).await;
    assert_eq!(first.offset, 0);
    let first_len = first.data.len();
    let mut assembled = vec![0u8; data.len()];
    assembled[..first_len].copy_from_slice(&first.data);

    // Drop the LAN leg mid-transfer; the runtime requeues at its offset.
    device.transport.disconnect();
    continuity.stop_lan().await;

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let header = read_file_header(&mut device.transport).await;
    assert_eq!(header.file_name, "big.bin");
    // The sender may have sent more than the first chunk before teardown, so
    // the requeued offset is at least that chunk and still inside the file.
    assert!(header.resume_offset >= first_len as u64);
    assert!(header.resume_offset <= data.len() as u64);
    assert_eq!(header.sha256, digest);
    // Peer kept less than the sender thought: rewind to the peer's offset.
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 200_000,
        })
        .await
        .unwrap();
    let (assembled, hash) = collect_remaining_frames(&mut device.transport, assembled).await;
    assert_eq!(hash.offset, data.len() as u64);
    assert_eq!(hash.sha256, digest);
    assert_eq!(assembled, data);

    let completed = wait_transfer_status(&mut event_rx, "completed").await;
    assert_eq!(completed.id, "ui-resume");
    assert_eq!(completed.transferred, data.len() as u64);
    continuity.stop_lan().await;
}

#[tokio::test]
async fn paused_transfer_requeues_and_resumes_from_offset() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, mut event_rx) = mpsc::channel(128);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let data = patterned_file(600_000);
    let digest = file_sha256(&data);
    continuity
        .send_file("ui-pause".into(), "pause.bin".into(), data.clone(), digest)
        .await
        .unwrap();
    let header = read_file_header(&mut device.transport).await;
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: 0,
        })
        .await
        .unwrap();
    let first = next_file_chunk(&mut device.transport).await;
    let first_len = first.data.len();
    let mut assembled = vec![0u8; data.len()];
    assembled[..first_len].copy_from_slice(&first.data);

    continuity.pause_transfer("ui-pause");
    let paused = wait_transfer_status(&mut event_rx, "paused").await;
    assert_eq!(paused.id, "ui-pause");
    assert_eq!(paused.transferred, first_len as u64);
    assert!(
        tokio::time::timeout(
            Duration::from_millis(250),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "paused transfer must not send frames"
    );

    continuity.resume_transfer("ui-pause");
    continuity.pump_lan().await;
    let header = read_file_header(&mut device.transport).await;
    assert_eq!(header.resume_offset, first_len as u64);
    device
        .transport
        .send_file_resume(&FileResume {
            transfer_id: header.transfer_id,
            next_offset: first_len as u64,
        })
        .await
        .unwrap();
    let (assembled, hash) = collect_remaining_frames(&mut device.transport, assembled).await;
    assert_eq!(hash.offset, data.len() as u64);
    assert_eq!(assembled, data);
    let completed = wait_transfer_status(&mut event_rx, "completed").await;
    assert_eq!(completed.id, "ui-pause");
    continuity.stop_lan().await;
}

#[tokio::test]
async fn send_file_rejects_bad_digest_before_queueing() {
    use base64::Engine;
    let continuity = Arc::new(ContinuityState::new());
    let encoded = base64::engine::general_purpose::STANDARD.encode(b"data");
    assert!(send_file_command(
        &continuity,
        "ui-bad".into(),
        "ok.txt".into(),
        encoded.clone(),
        "0".repeat(64),
    )
    .await
    .is_err());
    assert!(send_file_command(
        &continuity,
        "ui-bad".into(),
        "ok.txt".into(),
        "not base64!!".into(),
        openmirror_core::transport::file_transfer::file_sha256_hex(b"data"),
    )
    .await
    .is_err());
    assert!(send_file_command(
        &continuity,
        "ui-bad".into(),
        "../escape.txt".into(),
        encoded,
        openmirror_core::transport::file_transfer::file_sha256_hex(b"data"),
    )
    .await
    .is_err());

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(64);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    assert!(
        tokio::time::timeout(
            Duration::from_millis(300),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "rejected files must not be queued"
    );
    continuity.stop_lan().await;
}

#[tokio::test]
async fn incoming_transfer_resumes_partial_after_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(dir.path().to_path_buf());
    let (event_tx, mut event_rx) = mpsc::channel(64);

    let data = b"0123456789".to_vec();
    let digest = file_sha256(&data);
    let sender =
        FileTransferSender::new(9, "resume.txt", data.clone(), Some(4), Some(digest)).unwrap();

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx.clone())
        .await;
    device
        .transport
        .send_file_header(&sender.header(0).unwrap())
        .await
        .unwrap();
    let resume_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(resume_frame.frame_type, FRAME_TYPE_FILE_RESUME);
    let resume = FileResume::decode(&resume_frame.payload).unwrap();
    assert_eq!(resume.next_offset, 0);
    device
        .transport
        .send_file_chunk(&sender.chunk_at(0).unwrap())
        .await
        .unwrap();
    let progress = loop {
        let payload = next_transfer_event(&mut event_rx).await;
        if payload.status == "transferring" && payload.transferred >= 4 {
            break payload;
        }
    };
    assert_eq!(progress.transferred, 4);

    device.transport.disconnect();
    continuity.stop_lan().await;

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    device
        .transport
        .send_file_header(&sender.header(4).unwrap())
        .await
        .unwrap();
    let resume_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(resume_frame.frame_type, FRAME_TYPE_FILE_RESUME);
    let resume = FileResume::decode(&resume_frame.payload).unwrap();
    assert_eq!(resume.transfer_id, 9);
    assert_eq!(resume.next_offset, 4);
    let mut offset = 4;
    while let Some(chunk) = sender.chunk_at(offset) {
        device.transport.send_file_chunk(&chunk).await.unwrap();
        offset += chunk.data.len() as u64;
    }
    device
        .transport
        .send_file_hash(&sender.hash_at(offset).unwrap())
        .await
        .unwrap();

    let completed = wait_transfer_status(&mut event_rx, "completed").await;
    assert_eq!(completed.id, "recv-9");
    assert_eq!(completed.transferred, data.len() as u64);
    let path = completed.path.expect("final path");
    assert_eq!(std::fs::read(path).unwrap(), data);
    assert!(!dir.path().join("resume.txt.part").exists());
    continuity.stop_lan().await;
}

#[tokio::test]
async fn incoming_header_reuse_for_a_different_file_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_transfer_dir(dir.path().to_path_buf());
    let (event_tx, mut event_rx) = mpsc::channel(64);

    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let first = FileTransferHeader {
        transfer_id: 30,
        file_name: "a.txt".into(),
        total_size: 4,
        chunk_size: 4,
        resume_offset: 0,
        sha256: file_sha256(b"aaaa"),
    };
    device.transport.send_file_header(&first).await.unwrap();
    let resume_frame = next_data_frame(&mut device.transport).await;
    assert_eq!(resume_frame.frame_type, FRAME_TYPE_FILE_RESUME);

    let collision = FileTransferHeader {
        transfer_id: 30,
        file_name: "b.txt".into(),
        total_size: 4,
        chunk_size: 4,
        resume_offset: 0,
        sha256: file_sha256(b"bbbb"),
    };
    device.transport.send_file_header(&collision).await.unwrap();
    let error = wait_transfer_status(&mut event_rx, "error").await;
    assert_eq!(error.id, "recv-30");
    assert!(error
        .error
        .unwrap_or_default()
        .contains("reused for a different file"));
    assert!(!dir.path().join("a.txt.part").exists());
    assert!(!dir.path().join("a.txt").exists());
    assert!(!dir.path().join("b.txt").exists());
    continuity.stop_lan().await;
}

type RecordedVideoFrame = (Vec<u8>, u32, u32, u64);

#[derive(Default)]
struct RecordingVideoSink {
    frames: StdMutex<Vec<RecordedVideoFrame>>,
}

impl VideoSink for RecordingVideoSink {
    fn feed_video(
        &self,
        nal: &[u8],
        width: u32,
        height: u32,
        timestamp_us: u64,
    ) -> Result<(), String> {
        self.frames.lock().unwrap_or_else(|e| e.into_inner()).push((
            nal.to_vec(),
            width,
            height,
            timestamp_us,
        ));
        Ok(())
    }
}

fn valid_video_frame() -> QuicVideoFrame {
    QuicVideoFrame {
        seq: 7,
        timestamp_us: 42,
        codec: VIDEO_CODEC_H264,
        is_keyframe: true,
        width: 1080,
        height: 2400,
        data: vec![1, 2, 3, 4],
    }
}

#[tokio::test]
async fn loopback_lan_video_reaches_render_sink_at_true_aspect_ratio() {
    let capabilities = DESKTOP_LAN_CAPABILITIES | CAPABILITY_VIDEO;
    let (client, device) = loopback_with_capabilities(capabilities).await;
    let sink = Arc::new(RecordingVideoSink::default());
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_video_sink(sink.clone());
    assert_ne!(continuity.lan_capabilities() & CAPABILITY_VIDEO, 0);

    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    let frame = valid_video_frame();
    device
        .transport
        .send_video(&frame)
        .await
        .expect("send encrypted LAN video");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        if sink.frames.lock().unwrap().len() == 1 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "video never rendered"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    {
        let frames = sink.frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(
            frames[0],
            (
                frame.data.clone(),
                frame.width,
                frame.height,
                frame.timestamp_us
            )
        );
    }

    // The renderer fits the received 9:20 frame inside a 1600x900 viewport
    // without stretching it.
    let (x, y, w, h) = compute_render_rect(1600, 900, frame.width, frame.height);
    assert_eq!((x, y, w, h), (597, 0, 405, 900));

    continuity.stop_lan().await;
}

#[test]
fn hostile_or_misrouted_video_payloads_fail_closed_before_render() {
    let sink = Arc::new(RecordingVideoSink::default());
    let continuity = ContinuityState::new();
    continuity.set_video_sink(sink.clone());
    let valid = valid_video_frame().encode().expect("encode");
    let wrong_type = FrameType::ControlEvent as u32;
    let malformed = vec![0u8; 12];
    let mut bad_codec = valid.clone();
    bad_codec[16] = 2;
    let mut bad_dims_payload = valid.clone();
    bad_dims_payload[18..22].copy_from_slice(&0u32.to_le_bytes());
    let oversized = vec![0u8; LAN_VIDEO_MAX_PAYLOAD_BYTES + 1];

    for payload in [malformed, bad_codec, bad_dims_payload, oversized] {
        let frame = IncomingFrame {
            stream_id: STREAM_ID_VIDEO,
            frame_type: FrameType::VideoFrame as u32,
            seq: 0,
            payload,
        };
        dispatch_video_frame(&frame, &continuity);
    }
    for frame in [
        IncomingFrame {
            stream_id: STREAM_ID_CLIPBOARD,
            frame_type: FrameType::VideoFrame as u32,
            seq: 0,
            payload: valid.clone(),
        },
        IncomingFrame {
            stream_id: STREAM_ID_VIDEO,
            frame_type: wrong_type,
            seq: 0,
            payload: valid,
        },
    ] {
        dispatch_video_frame(&frame, &continuity);
    }
    assert!(
        sink.frames.lock().unwrap().is_empty(),
        "hostile video must never reach the renderer"
    );
}

#[tokio::test]
async fn unnegotiated_and_oversized_video_frames_fail_closed() {
    // No negotiated video capability: sender refuses to emit frames.
    let caps_without_video = DESKTOP_LAN_CAPABILITIES & !CAPABILITY_VIDEO;
    let (client, device) = loopback_with_capabilities(caps_without_video).await;
    let sink = Arc::new(RecordingVideoSink::default());
    let continuity = Arc::new(ContinuityState::new());
    continuity.set_video_sink(sink.clone());
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    assert!(device
        .transport
        .send_video(&valid_video_frame())
        .await
        .is_err());

    // Negotiated video, but oversized frames are rejected before framing.
    let (client, device) = loopback_with_capabilities(caps_without_video | CAPABILITY_VIDEO).await;
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(16);
    continuity.stop_lan().await;
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let oversized = QuicVideoFrame {
        data: vec![0u8; LAN_VIDEO_MAX_DATA_BYTES + 1],
        ..valid_video_frame()
    };
    assert!(device.transport.send_video(&oversized).await.is_err());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(sink.frames.lock().unwrap().is_empty());
    continuity.stop_lan().await;
}

async fn recv_control(transport: &mut QuicTransport) -> ControlEvent {
    let frame = next_data_frame(transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_INPUT_CONTROL);
    assert_eq!(frame.frame_type, FrameType::ControlEvent as u32);
    bincode::deserialize(&frame.payload).expect("control payload")
}

fn touch_input(action: &str, x: f32, y: f32, pointer_id: i32) -> TouchInput {
    TouchInput {
        action: action.into(),
        x,
        y,
        pointer_id,
        width: 1280,
        height: 720,
        frame_w: 1920,
        frame_h: 1080,
    }
}

#[tokio::test]
async fn verified_lan_session_sends_touch_key_scroll_and_keycode_end_to_end() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;

    let (mx, my) = map_touch_coords(640.0, 360.0, 1280, 720, 1920, 1080);
    send_touch_command(
        "device".into(),
        touch_input("down", 640.0, 360.0, 7),
        &state,
        &continuity,
    )
    .await
    .expect("touch down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(TouchEvent {
            pointer_id,
            action,
            x,
            y,
            pressure,
            ..
        }) => {
            assert_eq!(pointer_id, 7);
            assert_eq!(action, TouchAction::Down);
            assert_eq!((x, y), (mx, my));
            assert_eq!(pressure, 1.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    let keycode = map_keycode("KeyA").expect("KeyA maps");
    send_key_command("KeyA".into(), "down".into(), &state, &continuity)
        .await
        .expect("key");
    match recv_control(&mut device.transport).await {
        ControlEvent::Key(KeyEvent {
            keycode: got,
            action,
            character,
            modifiers,
            ..
        }) => {
            assert_eq!(got, keycode);
            assert_eq!(action, KeyAction::Down);
            assert_eq!(character, None);
            assert_eq!(modifiers, 0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    send_scroll_command(0.0, -120.0, &state, &continuity)
        .await
        .expect("scroll");
    match recv_control(&mut device.transport).await {
        ControlEvent::Scroll(ScrollEvent {
            hscroll, vscroll, ..
        }) => {
            assert_eq!(hscroll, 0.0);
            assert_eq!(vscroll, -120.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    send_keycode_command(187, "up".into(), &state, &continuity)
        .await
        .expect("raw keycode");
    match recv_control(&mut device.transport).await {
        ControlEvent::Key(event) => {
            assert_eq!(event.keycode, 187);
            assert_eq!(event.action, KeyAction::Up);
            assert_eq!(event.character, None);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    for rotation in 0..=3 {
        send_rotate_command(rotation, &state, &continuity)
            .await
            .expect("rotate");
        match recv_control(&mut device.transport).await {
            ControlEvent::Rotate(event) => {
                assert_eq!(event.rotation, rotation);
                assert!(event.timestamp_us > 0);
            }
            other => panic!("unexpected control event: {other:?}"),
        }
    }

    for (name, expected) in [
        ("screen_off", DeviceControlAction::ScreenOff),
        ("stay_awake_on", DeviceControlAction::StayAwakeOn),
        ("stay_awake_off", DeviceControlAction::StayAwakeOff),
        ("power", DeviceControlAction::Power),
        ("volume_up", DeviceControlAction::VolumeUp),
        ("volume_down", DeviceControlAction::VolumeDown),
    ] {
        send_device_control_command(name.into(), &state, &continuity)
            .await
            .unwrap_or_else(|e| panic!("device control {name}: {e}"));
        match recv_control(&mut device.transport).await {
            ControlEvent::DeviceControl(DeviceControlEvent { action, .. }) => {
                assert_eq!(action, expected, "device control {name}");
            }
            other => panic!("unexpected control event: {other:?}"),
        }
    }

    send_input_mode_command("uhid".into(), &state, &continuity)
        .await
        .expect("input mode");
    match recv_control(&mut device.transport).await {
        ControlEvent::InputMode(event) => {
            assert_eq!(
                event.mode,
                openmirror_core::protocol::control::InputMode::Uhid
            );
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    send_relative_mouse_command(-12, 34, 0x15, &state, &continuity)
        .await
        .expect("relative mouse");
    match recv_control(&mut device.transport).await {
        ControlEvent::RelativeMouse(event) => {
            assert_eq!((event.dx, event.dy, event.buttons), (-12, 34, 0x15));
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Invalid inputs fail closed before anything reaches the LAN channel.
    assert!(
        send_keycode_command(122, "down".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(
        send_key_command("NotAKey".into(), "down".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_scroll_command(f32::NAN, 0.0, &state, &continuity)
        .await
        .is_err());
    assert!(
        send_device_control_command("unknown".into(), &state, &continuity)
            .await
            .is_err()
    );
    for rotation in [-1, 4, 90] {
        assert!(send_rotate_command(rotation, &state, &continuity)
            .await
            .is_err());
    }
    assert!(
        send_input_mode_command("unknown".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(
        send_relative_mouse_command(32768, 0, 0, &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_touch_command(
        "device".into(),
        touch_input("down", 1.0, 1.0, -1),
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(tokio::time::timeout(
        Duration::from_millis(250),
        next_data_frame(&mut device.transport)
    )
    .await
    .is_err());

    continuity.stop_lan().await;
}

#[tokio::test]
async fn verified_lan_session_sends_modifiers_characters_repeats_and_bounded_text() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;

    // Modifier/meta state + a Unicode character on a mapped key.
    send_key_with_meta_command(
        "KeyA".into(),
        "down".into(),
        0x1001,
        Some("é".into()),
        &state,
        &continuity,
    )
    .await
    .expect("modified unicode key down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Key(KeyEvent {
            keycode,
            action,
            character,
            modifiers,
            ..
        }) => {
            assert_eq!(keycode, 29);
            assert_eq!(action, KeyAction::Down);
            assert_eq!(character, Some('é'));
            assert_eq!(modifiers, 0x1001);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    send_key_with_meta_command(
        "KeyA".into(),
        "up".into(),
        0x1001,
        Some("é".into()),
        &state,
        &continuity,
    )
    .await
    .expect("modified unicode key up");
    match recv_control(&mut device.transport).await {
        ControlEvent::Key(event) => {
            assert_eq!(event.action, KeyAction::Up);
            assert_eq!(event.character, Some('é'));
            assert_eq!(event.modifiers, 0x1001);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Repeated Down events reach the device (Android derives repeatCount).
    for _ in 0..2 {
        send_key_with_meta_command("KeyA".into(), "down".into(), 0, None, &state, &continuity)
            .await
            .expect("repeat down");
        match recv_control(&mut device.transport).await {
            ControlEvent::Key(KeyEvent {
                keycode, action, ..
            }) => {
                assert_eq!(keycode, 29);
                assert_eq!(action, KeyAction::Down);
            }
            other => panic!("unexpected control event: {other:?}"),
        }
    }

    // An unmapped key with a single character falls back to Text on Down;
    // its Up is a paired no-op (no raw unmatched keycode).
    send_key_with_meta_command(
        "UnmappedKey".into(),
        "down".into(),
        0,
        Some("🚀".into()),
        &state,
        &continuity,
    )
    .await
    .expect("unmapped character down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Text(TextEvent { text }) => assert_eq!(text, "🚀"),
        other => panic!("unexpected control event: {other:?}"),
    }
    send_key_with_meta_command(
        "UnmappedKey".into(),
        "up".into(),
        0,
        Some("🚀".into()),
        &state,
        &continuity,
    )
    .await
    .expect("unmapped character up no-op");

    // Bounded Unicode text commit (composition/IME).
    send_text_command("héllo 🚀".into(), &state, &continuity)
        .await
        .expect("text commit");
    match recv_control(&mut device.transport).await {
        ControlEvent::Text(TextEvent { text }) => assert_eq!(text, "héllo 🚀"),
        other => panic!("unexpected control event: {other:?}"),
    }
    send_text_command("a".repeat(TEXT_INPUT_MAX_BYTES), &state, &continuity)
        .await
        .expect("text at cap");
    match recv_control(&mut device.transport).await {
        ControlEvent::Text(TextEvent { text }) => {
            assert_eq!(text.len(), TEXT_INPUT_MAX_BYTES);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Invalid input fails closed before anything reaches the channel.
    assert!(send_key_with_meta_command(
        "KeyA".into(),
        "down".into(),
        0x800000,
        None,
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(send_key_with_meta_command(
        "KeyA".into(),
        "down".into(),
        0,
        Some("ab".into()),
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(send_key_with_meta_command(
        "KeyA".into(),
        "up".into(),
        0,
        Some(String::new()),
        &state,
        &continuity
    )
    .await
    .is_err());
    assert!(send_key_with_meta_command(
        "UnmappedKey".into(),
        "down".into(),
        0,
        None,
        &state,
        &continuity
    )
    .await
    .is_err());
    assert!(send_text_command(String::new(), &state, &continuity)
        .await
        .is_err());
    assert!(
        send_text_command("a".repeat(TEXT_INPUT_MAX_BYTES + 1), &state, &continuity)
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(
            Duration::from_millis(250),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "invalid input must not send control frames"
    );

    continuity.stop_lan().await;
}

#[tokio::test]
async fn lan_touch_tap_and_swipe_use_the_shared_coordinate_mapping() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;

    // Tap: down + up within 10 device px -> one Up (no Move).
    let (down_x, down_y) = map_touch_coords(640.0, 360.0, 1280, 720, 1920, 1080);
    let (up_x, up_y) = map_touch_coords(645.0, 364.0, 1280, 720, 1920, 1080);
    send_touch_command(
        "device".into(),
        touch_input("down", 640.0, 360.0, 1),
        &state,
        &continuity,
    )
    .await
    .expect("tap down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.pointer_id, 1);
            assert_eq!(event.action, TouchAction::Down);
            assert_eq!((event.x, event.y), (down_x, down_y));
            assert_eq!(event.pressure, 1.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    send_touch_command(
        "device".into(),
        touch_input("up", 645.0, 364.0, 1),
        &state,
        &continuity,
    )
    .await
    .expect("tap up");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.pointer_id, 1);
            assert_eq!(event.action, TouchAction::Up);
            assert_eq!((event.x, event.y), (up_x, up_y));
            assert_eq!(event.pressure, 0.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Swipe: up beyond threshold -> Move then Up.
    let (start_x, start_y) = map_touch_coords(100.0, 100.0, 1280, 720, 1920, 1080);
    let (end_x, end_y) = map_touch_coords(400.0, 400.0, 1280, 720, 1920, 1080);
    send_touch_command(
        "device".into(),
        touch_input("down", 100.0, 100.0, 2),
        &state,
        &continuity,
    )
    .await
    .expect("swipe down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.action, TouchAction::Down);
            assert_eq!((event.x, event.y), (start_x, start_y));
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    send_touch_command(
        "device".into(),
        touch_input("up", 400.0, 400.0, 2),
        &state,
        &continuity,
    )
    .await
    .expect("swipe up");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.action, TouchAction::Move);
            assert_eq!((event.x, event.y), (end_x, end_y));
            assert_eq!(event.pressure, 1.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.action, TouchAction::Up);
            assert_eq!((event.x, event.y), (end_x, end_y));
            assert_eq!(event.pressure, 0.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Lost-pointer cancel now reaches the wire instead of being dropped.
    let (cancel_x, cancel_y) = map_touch_coords(220.0, 240.0, 1280, 720, 1920, 1080);
    send_touch_command(
        "device".into(),
        touch_input("down", 220.0, 240.0, 3),
        &state,
        &continuity,
    )
    .await
    .expect("cancel test down");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => assert_eq!(event.action, TouchAction::Down),
        other => panic!("unexpected control event: {other:?}"),
    }
    send_touch_command(
        "device".into(),
        touch_input("cancel", 220.0, 240.0, 3),
        &state,
        &continuity,
    )
    .await
    .expect("single-touch cancel");
    match recv_control(&mut device.transport).await {
        ControlEvent::Touch(event) => {
            assert_eq!(event.pointer_id, 3);
            assert_eq!(event.action, TouchAction::Cancel);
            assert_eq!((event.x, event.y), (cancel_x, cancel_y));
            assert_eq!(event.pressure, 0.0);
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    continuity.stop_lan().await;
}

fn multi_touch_input(pointers: Vec<(&str, f32, f32, i32)>) -> MultiTouchInput {
    MultiTouchInput {
        pointers: pointers
            .into_iter()
            .map(|(action, x, y, pointer_id)| MultiTouchPointerInput {
                action: action.into(),
                x,
                y,
                pointer_id,
            })
            .collect(),
        width: 1280,
        height: 720,
        frame_w: 1920,
        frame_h: 1080,
    }
}

#[tokio::test]
async fn verified_lan_session_sends_mapped_multi_touch_and_cancels_active_pointers() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;

    let (x0, y0) = map_touch_coords(640.0, 360.0, 1280, 720, 1920, 1080);
    let (x1, y1) = map_touch_coords(0.0, 720.0, 1280, 720, 1920, 1080);
    send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("down", 640.0, 360.0, 0), ("down", 0.0, 720.0, 1)]),
        &state,
        &continuity,
    )
    .await
    .expect("multi-touch down");
    match recv_control(&mut device.transport).await {
        ControlEvent::MultiTouch(event) => {
            assert_eq!(event.pointers.len(), 2);
            assert_eq!(
                event.pointers[0],
                TouchPointer {
                    pointer_id: 0,
                    action: TouchAction::Down,
                    x: x0,
                    y: y0,
                    pressure: 1.0,
                }
            );
            assert_eq!(
                event.pointers[1],
                TouchPointer {
                    pointer_id: 1,
                    action: TouchAction::Down,
                    x: x1,
                    y: y1,
                    pressure: 1.0,
                }
            );
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    let (mx0, my0) = map_touch_coords(600.0, 300.0, 1280, 720, 1920, 1080);
    let (mx1, my1) = map_touch_coords(100.0, 600.0, 1280, 720, 1920, 1080);
    send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("move", 600.0, 300.0, 0), ("move", 100.0, 600.0, 1)]),
        &state,
        &continuity,
    )
    .await
    .expect("multi-touch move");
    match recv_control(&mut device.transport).await {
        ControlEvent::MultiTouch(event) => {
            assert_eq!(event.pointers.len(), 2);
            assert_eq!(
                event.pointers[0],
                TouchPointer {
                    pointer_id: 0,
                    action: TouchAction::Move,
                    x: mx0,
                    y: my0,
                    pressure: 1.0,
                }
            );
            assert_eq!(
                event.pointers[1],
                TouchPointer {
                    pointer_id: 1,
                    action: TouchAction::Move,
                    x: mx1,
                    y: my1,
                    pressure: 1.0,
                }
            );
        }
        other => panic!("unexpected control event: {other:?}"),
    }

    // Cancel arrives for one lost pointer; the backend must cancel every
    // active pointer so Android never keeps a phantom finger down.
    send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("cancel", 600.0, 300.0, 0)]),
        &state,
        &continuity,
    )
    .await
    .expect("multi-touch cancel");
    match recv_control(&mut device.transport).await {
        ControlEvent::MultiTouch(event) => {
            assert_eq!(event.pointers.len(), 2);
            let mut got: Vec<(i32, TouchAction, f32)> = event
                .pointers
                .iter()
                .map(|p| (p.pointer_id, p.action, p.pressure))
                .collect();
            got.sort_by_key(|p| p.0);
            assert_eq!(
                got,
                vec![(0, TouchAction::Cancel, 0.0), (1, TouchAction::Cancel, 0.0),]
            );
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    continuity.stop_lan().await;
}

#[tokio::test]
async fn multi_touch_rejects_invalid_and_unverified_input_without_frames() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let state = SessionState::new();
    assert!(
        send_multi_touch_command(
            "device".into(),
            multi_touch_input(vec![("down", 10.0, 10.0, 0)]),
            &state,
            &continuity,
        )
        .await
        .is_err(),
        "unverified session must reject multi-touch"
    );
    *state.sas_verified.lock().await = true;

    let too_many = (0..11).map(|i| ("down", 10.0, 10.0, i)).collect();
    for input in [
        multi_touch_input(vec![]),
        multi_touch_input(too_many),
        multi_touch_input(vec![("down", 10.0, 10.0, 0), ("move", 20.0, 20.0, 0)]),
        multi_touch_input(vec![("down", 10.0, 10.0, -1)]),
        multi_touch_input(vec![("down", 10.0, 10.0, 32)]),
        multi_touch_input(vec![("bogus", 10.0, 10.0, 0)]),
    ] {
        assert!(
            send_multi_touch_command("device".into(), input, &state, &continuity)
                .await
                .is_err()
        );
    }
    assert!(tokio::time::timeout(
        Duration::from_millis(250),
        next_data_frame(&mut device.transport)
    )
    .await
    .is_err());

    // A rejected batch must not disturb tracked active pointers.
    send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("down", 20.0, 20.0, 5)]),
        &state,
        &continuity,
    )
    .await
    .expect("valid down");
    match recv_control(&mut device.transport).await {
        ControlEvent::MultiTouch(event) => {
            assert_eq!(event.pointers[0].pointer_id, 5);
            assert_eq!(event.pointers[0].action, TouchAction::Down);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    assert!(send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("down", 20.0, 20.0, 5), ("move", 20.0, 20.0, 5)]),
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(tokio::time::timeout(
        Duration::from_millis(250),
        next_data_frame(&mut device.transport)
    )
    .await
    .is_err());
    send_multi_touch_command(
        "device".into(),
        multi_touch_input(vec![("cancel", 0.0, 0.0, 0)]),
        &state,
        &continuity,
    )
    .await
    .expect("cancel active");
    match recv_control(&mut device.transport).await {
        ControlEvent::MultiTouch(event) => {
            assert_eq!(event.pointers.len(), 1);
            assert_eq!(event.pointers[0].pointer_id, 5);
            assert_eq!(event.pointers[0].action, TouchAction::Cancel);
        }
        other => panic!("unexpected control event: {other:?}"),
    }
    continuity.stop_lan().await;
}

#[tokio::test]
async fn unverified_stopped_and_missing_sessions_cannot_send_control() {
    // Missing session: verified SAS flag alone never produces a send.
    let continuity = Arc::new(ContinuityState::new());
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;
    assert!(send_touch_command(
        "device".into(),
        touch_input("down", 1.0, 1.0, 1),
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(
        send_key_command("KeyA".into(), "down".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_keycode_command(3, "down".into(), &state, &continuity)
        .await
        .is_err());
    assert!(send_scroll_command(0.0, 1.0, &state, &continuity)
        .await
        .is_err());
    assert!(send_text_command("no session".into(), &state, &continuity)
        .await
        .is_err());
    assert!(
        send_device_control_command("screen_off".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_rotate_command(1, &state, &continuity).await.is_err());

    // Active LAN session, but SAS not verified for this session.
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(4);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;
    let unverified = SessionState::new();
    assert!(
        send_key_command("KeyA".into(), "down".into(), &unverified, &continuity)
            .await
            .is_err()
    );
    assert!(
        send_keycode_command(3, "down".into(), &unverified, &continuity)
            .await
            .is_err()
    );
    assert!(send_scroll_command(0.0, 1.0, &unverified, &continuity)
        .await
        .is_err());
    assert!(
        send_text_command("blocked".into(), &unverified, &continuity)
            .await
            .is_err()
    );
    assert!(send_key_with_meta_command(
        "KeyA".into(),
        "down".into(),
        0,
        Some("é".into()),
        &unverified,
        &continuity,
    )
    .await
    .is_err());
    assert!(send_touch_command(
        "device".into(),
        touch_input("down", 1.0, 1.0, 1),
        &unverified,
        &continuity,
    )
    .await
    .is_err());
    assert!(send_rotate_command(2, &unverified, &continuity)
        .await
        .is_err());
    assert!(
        send_device_control_command("power".into(), &unverified, &continuity)
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(
            Duration::from_millis(200),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "unverified session must not send control frames"
    );

    // Stopped session: LAN handle is gone and no USB sender exists.
    continuity.stop_lan().await;
    assert!(
        send_key_command("KeyA".into(), "down".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_touch_command(
        "device".into(),
        touch_input("down", 1.0, 1.0, 1),
        &state,
        &continuity,
    )
    .await
    .is_err());
    assert!(
        send_device_control_command("volume_up".into(), &state, &continuity)
            .await
            .is_err()
    );
    assert!(send_rotate_command(3, &state, &continuity).await.is_err());
}

#[test]
fn default_device_permissions_leave_sensitive_features_off() {
    let continuity = ContinuityState::new();
    for capability in [CAPABILITY_VIDEO, CAPABILITY_CONTROL] {
        assert!(continuity.allows(capability));
        assert!(continuity.usb_allows(capability));
    }
    for capability in [
        CAPABILITY_CLIPBOARD,
        CAPABILITY_NOTIFICATIONS,
        CAPABILITY_FILE_TRANSFER,
        CAPABILITY_AUDIO,
    ] {
        assert!(!continuity.allows(capability), "LAN default {capability}");
        assert!(!continuity.usb_allows(capability), "USB default {capability}");
    }

    continuity.set_active_permissions("fp", KNOWN_CAPABILITIES);
    assert!(continuity.allows(CAPABILITY_AUDIO));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
    continuity.clear_active_permissions();
    assert!(continuity.allows(CAPABILITY_CONTROL));
    assert!(!continuity.allows(CAPABILITY_CLIPBOARD));
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
}

const USB_DEVICE_FP: &str = "0011223344556677";
const OTHER_DEVICE_FP: &str = "8899aabbccddeeff";

#[tokio::test]
async fn usb_permissions_loaded_from_db_drive_allows() {
    let (_dir, db_state) = test_db_state().await;
    {
        let guard = db_state.db.lock().await;
        let db = guard.as_ref().unwrap();
        db.upsert_paired_device(USB_DEVICE_FP, "Phone", "android")
            .unwrap();
        db.set_paired_device_permissions(USB_DEVICE_FP, CAPABILITY_VIDEO | CAPABILITY_CONTROL)
            .unwrap();
    }

    let continuity = ContinuityState::new();
    // Unknown identity keeps safe defaults (video + control, audio off).
    assert!(continuity.usb_allows(CAPABILITY_VIDEO));
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
    continuity.store_usb_video_identity("SERIAL", USB_DEVICE_FP);
    crate::commands::session::apply_usb_identity_permissions(&continuity, &db_state, USB_DEVICE_FP)
        .await;
    assert!(continuity.usb_allows(CAPABILITY_VIDEO));
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));

    // DB mask with audio on and video/control off drives the next session.
    {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .unwrap()
            .set_paired_device_permissions(USB_DEVICE_FP, CAPABILITY_AUDIO)
            .unwrap();
    }
    let continuity = ContinuityState::new();
    continuity.store_usb_video_identity("SERIAL", USB_DEVICE_FP);
    crate::commands::session::apply_usb_identity_permissions(&continuity, &db_state, USB_DEVICE_FP)
        .await;
    assert!(!continuity.usb_allows(CAPABILITY_VIDEO));
    assert!(!continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(continuity.usb_allows(CAPABILITY_AUDIO));
}

#[tokio::test]
async fn usb_and_lan_permission_masks_stay_isolated() {
    let (_dir, db_state) = test_db_state().await;
    {
        let guard = db_state.db.lock().await;
        let db = guard.as_ref().unwrap();
        db.upsert_paired_device(USB_DEVICE_FP, "Phone", "android")
            .unwrap();
        db.set_paired_device_permissions(USB_DEVICE_FP, CAPABILITY_VIDEO | CAPABILITY_CONTROL)
            .unwrap();
    }

    let continuity = ContinuityState::new();
    continuity.set_active_permissions(OTHER_DEVICE_FP, KNOWN_CAPABILITIES);
    continuity.store_usb_video_identity("SERIAL", USB_DEVICE_FP);
    crate::commands::session::apply_usb_identity_permissions(&continuity, &db_state, USB_DEVICE_FP)
        .await;

    // LAN decisions use the active LAN device mask; USB decisions use only
    // the USB device's stored mask.
    assert!(continuity.allows(CAPABILITY_AUDIO));
    assert!(continuity.allows(CAPABILITY_CLIPBOARD));
    assert!(continuity.usb_allows(CAPABILITY_VIDEO));
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
    assert!(!continuity.usb_allows(CAPABILITY_CLIPBOARD));

    continuity.set_active_permissions(OTHER_DEVICE_FP, CAPABILITY_VIDEO | CAPABILITY_AUDIO);
    assert!(!continuity.allows(CAPABILITY_CONTROL));
    assert!(continuity.allows(CAPABILITY_AUDIO));
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
}

#[tokio::test]
async fn live_usb_permission_update_applies_without_reconnect_and_cleanup_clears_it() {
    let continuity = ContinuityState::new();
    continuity.store_usb_video_identity("SERIAL", USB_DEVICE_FP);
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));

    continuity.apply_device_permissions(USB_DEVICE_FP, CAPABILITY_VIDEO);
    assert!(!continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(continuity.usb_allows(CAPABILITY_VIDEO));

    continuity.apply_device_permissions(
        USB_DEVICE_FP,
        CAPABILITY_VIDEO | CAPABILITY_CONTROL | CAPABILITY_AUDIO,
    );
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(continuity.usb_allows(CAPABILITY_AUDIO));

    continuity.apply_device_permissions(OTHER_DEVICE_FP, 0);
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));

    continuity.apply_device_permissions(USB_DEVICE_FP, CAPABILITY_VIDEO);
    assert!(!continuity.usb_allows(CAPABILITY_CONTROL));

    // USB session cleanup drops the cached mask; a new session starts from
    // safe defaults instead of inheriting the previous device's switches.
    continuity.clear_usb_video_capabilities("SERIAL");
    assert_eq!(continuity.usb_video_fingerprint(), None);
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    continuity.store_usb_video_identity("SERIAL2", OTHER_DEVICE_FP);
    assert!(continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(!continuity.usb_allows(CAPABILITY_AUDIO));
}

#[tokio::test]
async fn saved_lan_reconnect_uses_stored_permissions_mask() {
    let (_dir, db_state) = test_db_state().await;
    let stored_mask = CAPABILITY_VIDEO | CAPABILITY_CLIPBOARD;
    let endpoint = LanEndpoint {
        fingerprint_hex: USB_DEVICE_FP.into(),
        label: "phone".into(),
        platform: Platform::Android,
        capabilities: DESKTOP_LAN_CAPABILITIES,
        host: "127.0.0.1".into(),
        port: 7200,
    };
    {
        let guard = db_state.db.lock().await;
        let db = guard.as_ref().unwrap();
        db.upsert_paired_device(USB_DEVICE_FP, "Phone", "android")
            .unwrap();
        db.set_paired_device_permissions(USB_DEVICE_FP, stored_mask)
            .unwrap();
        db.save_lan_endpoint(&endpoint).unwrap();
    }
    let endpoint = {
        let guard = db_state.db.lock().await;
        guard
            .as_ref()
            .unwrap()
            .list_lan_endpoints()
            .unwrap()
            .remove(0)
    };

    let permissions = super::lan_session::saved_endpoint_permissions(&db_state, &endpoint).await;
    assert_eq!(permissions, stored_mask);

    let continuity = Arc::new(ContinuityState::new());
    let negotiated = continuity.lan_capabilities_for_permissions(permissions);
    assert_eq!(
        negotiated & CAPABILITY_CONTROL,
        0,
        "control is denied in the stored mask before negotiation"
    );
    assert_ne!(
        continuity.lan_capabilities_for_permissions(DEFAULT_DEVICE_PERMISSIONS)
            & CAPABILITY_CONTROL,
        0
    );

    let (client, _device) = loopback_with_capabilities(negotiated).await;
    let pairing = pair_session(&client);
    let (event_tx, _event_rx) = mpsc::channel(16);
    continuity
        .install_lan_with_permissions(
            client,
            pairing,
            true,
            USB_DEVICE_FP.into(),
            permissions,
            event_tx,
        )
        .await;
    assert!(continuity.allows(CAPABILITY_CLIPBOARD));
    assert!(!continuity.allows(CAPABILITY_CONTROL));
    assert!(
        continuity.send_control(&[]).await.is_err(),
        "disabled control is rejected on the installed leg"
    );
}

#[test]
fn disabled_video_and_inbound_features_never_reach_the_runtime() {
    let continuity = ContinuityState::new();
    let sink = Arc::new(RecordingVideoSink::default());
    continuity.set_video_sink(sink.clone());
    continuity.set_active_permissions("fp", CAPABILITY_CONTROL);
    let frame = IncomingFrame {
        stream_id: STREAM_ID_VIDEO,
        frame_type: FrameType::VideoFrame as u32,
        seq: 0,
        payload: valid_video_frame().encode().unwrap(),
    };
    dispatch_video_frame(&frame, &continuity);
    assert!(!continuity.allows(CAPABILITY_VIDEO));
    assert!(sink.frames.lock().unwrap().is_empty());
}

#[tokio::test]
async fn paired_device_permission_switches_apply_live_and_gate_both_directions() {
    let (client, mut device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(32);
    continuity
        .install_lan_with_permissions(
            client,
            pairing,
            true,
            "fp".into(),
            DEFAULT_DEVICE_PERMISSIONS,
            event_tx,
        )
        .await;

    assert!(continuity.send_clipboard("blocked".into()).await.is_err());
    assert!(continuity
        .send_notification_reply(1, "blocked".into())
        .await
        .is_err());
    assert!(continuity
        .send_file(
            "ui-denied".into(),
            "denied.txt".into(),
            b"no".to_vec(),
            file_sha256(b"no"),
        )
        .await
        .is_err());

    let sender = FileTransferSender::new(77, "inbound.txt", b"no".to_vec(), Some(4), None)
        .unwrap();
    device
        .transport
        .send_file_header(&sender.header(0).unwrap())
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(250),
            next_data_frame(&mut device.transport)
        )
        .await
        .is_err(),
        "disabled file transfer must reject inbound headers"
    );

    // Enabling the switch applies to the live leg without reconnecting.
    continuity.apply_device_permissions("fp", KNOWN_CAPABILITIES);
    continuity
        .send_clipboard("allowed".into())
        .await
        .expect("clipboard enabled");
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(parse_clipboard_event(&frame.payload).unwrap(), "allowed");

    // Disabling clipboard again blocks outbound immediately; a switch for a
    // different device does not leak into this session.
    continuity.apply_device_permissions("fp", CAPABILITY_VIDEO | CAPABILITY_CONTROL);
    assert!(continuity.send_clipboard("blocked again".into()).await.is_err());
    continuity.apply_device_permissions("other", KNOWN_CAPABILITIES);
    assert!(continuity.send_clipboard("still blocked".into()).await.is_err());
    continuity.stop_lan().await;
}

#[tokio::test]
async fn disabled_control_is_rejected_over_lan_and_usb_paths() {
    let (client, _device) = loopback().await;
    let pairing = pair_session(&client);
    let continuity = Arc::new(ContinuityState::new());
    let (event_tx, _event_rx) = mpsc::channel(16);
    continuity
        .install_lan_with_permissions(
            client,
            pairing,
            true,
            "fp".into(),
            CAPABILITY_VIDEO,
            event_tx,
        )
        .await;
    let state = SessionState::new();
    *state.sas_verified.lock().await = true;

    assert!(
        send_touch_command(
            "device".into(),
            touch_input("down", 1.0, 1.0, 1),
            &state,
            &continuity,
        )
        .await
        .is_err()
    );
    assert!(send_key_command("KeyA".into(), "down".into(), &state, &continuity)
        .await
        .is_err());
    assert!(send_keycode_command(3, "down".into(), &state, &continuity)
        .await
        .is_err());
    assert!(send_scroll_command(0.0, 1.0, &state, &continuity)
        .await
        .is_err());
    assert!(send_rotate_command(90, &state, &continuity)
        .await
        .is_err());

    // USB fallback uses the USB device's own permission gate; no silent send
    // when off.
    continuity.stop_lan().await;
    continuity.store_usb_video_identity("MOCKUSB1", "fp");
    continuity.apply_device_permissions("fp", CAPABILITY_VIDEO);
    assert!(!continuity.usb_allows(CAPABILITY_CONTROL));
    assert!(
        send_touch_command(
            "device".into(),
            touch_input("down", 1.0, 1.0, 1),
            &state,
            &continuity,
        )
        .await
        .is_err()
    );
    assert!(send_rotate_command(90, &state, &continuity)
        .await
        .is_err());
}


#[test]
fn video_prefs_map_fail_closed_and_usb_identity_binds_capabilities() {
    let ok = video_settings_from_prefs("h265", 1280, 30, 8_000).unwrap();
    assert_eq!(ok.codec, VIDEO_CODEC_H265);
    assert_eq!(ok.max_size, 1280);
    assert!(video_settings_from_prefs("vp9", 0, 30, 8_000).is_err());
    assert!(video_settings_from_prefs("h264", 63, 30, 8_000).is_err());
    assert!(video_settings_from_prefs("h264", 0, 0, 8_000).is_err());
    assert!(video_settings_from_prefs("h264", 0, 30, 999).is_err());

    let continuity = ContinuityState::new();
    let caps = VideoCapabilities {
        codecs: vec![VideoCodecSupport {
            codec: VIDEO_CODEC_H264,
            max_width: 1920,
            max_height: 1080,
            max_fps: 30,
            min_bitrate_kbps: 1_000,
            max_bitrate_kbps: 8_000,
        }],
    };
    let before = continuity.store_usb_video_capabilities("SERIAL", caps.clone());
    assert_eq!(before.fingerprint, None);
    assert_eq!(before.serial.as_deref(), Some("SERIAL"));
    assert!(continuity.video_capabilities_for("fp").is_none());
    let bound = continuity
        .store_usb_video_identity("SERIAL", "fp")
        .expect("identity binds capabilities");
    assert_eq!(bound.fingerprint.as_deref(), Some("fp"));
    assert_eq!(continuity.video_capabilities_for("fp"), Some(caps));
    continuity.clear_usb_video_capabilities("SERIAL");
    assert_eq!(continuity.usb_video_fingerprint(), None);
}

#[tokio::test]
async fn loopback_lan_video_capabilities_negotiate_and_apply_live_settings() {
    let capabilities = DESKTOP_LAN_CAPABILITIES | CAPABILITY_VIDEO;
    let (client, mut device) = loopback_with_capabilities(capabilities).await;
    let continuity = Arc::new(ContinuityState::new());
    let pairing = pair_session(&client);
    let (event_tx, mut event_rx) = mpsc::channel(16);
    continuity
        .install_lan(client, pairing, true, "fp".into(), event_tx)
        .await;

    // A persisted selection is stored before the device reports support; it
    // is sent automatically once capabilities arrive, clamped to support.
    continuity.set_lan_video_prefs(
        "fp",
        VideoSettings {
            codec: VIDEO_CODEC_H265,
            max_size: 4096,
            max_fps: 60,
            bitrate_kbps: 20_000,
        },
    );
    let caps = VideoCapabilities {
        codecs: vec![VideoCodecSupport {
            codec: VIDEO_CODEC_H264,
            max_width: 1920,
            max_height: 1080,
            max_fps: 30,
            min_bitrate_kbps: 1_000,
            max_bitrate_kbps: 8_000,
        }],
    };
    device
        .transport
        .send_video_capabilities(&caps)
        .await
        .expect("send capabilities");

    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("capabilities event timeout")
        .expect("capabilities event");
    match event {
        LanEvent::VideoCapabilities(payload) => {
            assert_eq!(payload.fingerprint.as_deref(), Some("fp"));
            assert_eq!(payload.codecs[0].codec, "h264");
            assert_eq!(payload.codecs[0].max_fps, 30);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(continuity.video_capabilities_for("fp"), Some(caps.clone()));

    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_VIDEO_SETTINGS);
    let settings = VideoSettings::decode(&frame.payload).unwrap();
    assert_eq!(
        settings,
        VideoSettings {
            codec: VIDEO_CODEC_H264,
            max_size: 1920,
            max_fps: 30,
            bitrate_kbps: 8_000,
        }
    );

    // Live apply clamps against the known capabilities and transmits 0x14.
    let applied = continuity
        .send_lan_video_settings(
            "fp",
            VideoSettings {
                codec: VIDEO_CODEC_H264,
                max_size: 1280,
                max_fps: 24,
                bitrate_kbps: 6_000,
            },
        )
        .await
        .expect("live apply");
    assert!(applied);
    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_VIDEO_SETTINGS);
    assert_eq!(
        VideoSettings::decode(&frame.payload).unwrap(),
        VideoSettings {
            codec: VIDEO_CODEC_H264,
            max_size: 1280,
            max_fps: 24,
            bitrate_kbps: 6_000,
        }
    );

    // Unknown device / different fingerprint is a no-op, not a send.
    assert!(!continuity
        .send_lan_video_settings(
            "other",
            VideoSettings {
                codec: VIDEO_CODEC_H264,
                max_size: 0,
                max_fps: 30,
                bitrate_kbps: 4_000,
            },
        )
        .await
        .expect("unknown fingerprint"));
    continuity.stop_lan().await;
}

#[tokio::test]
async fn lan_video_capabilities_are_ignored_until_sas_confirmed() {
    let capabilities = DESKTOP_LAN_CAPABILITIES | CAPABILITY_VIDEO;
    let (client, mut device) = loopback_with_capabilities(capabilities).await;
    let continuity = Arc::new(ContinuityState::new());
    let pairing = pair_session(&client);
    let fp = "0011223344556677";
    let (event_tx, mut event_rx) = mpsc::channel(16);
    // Install trusted to avoid touching the OS keychain in unit tests, then
    // lock the runtime to exercise the pre-SAS capability gate.
    continuity
        .install_lan(client, pairing, true, fp.into(), event_tx)
        .await;
    continuity.set_unlocked(false);

    let caps = VideoCapabilities {
        codecs: vec![VideoCodecSupport {
            codec: VIDEO_CODEC_H264,
            max_width: 1920,
            max_height: 1080,
            max_fps: 30,
            min_bitrate_kbps: 1_000,
            max_bitrate_kbps: 8_000,
        }],
    };
    device
        .transport
        .send_video_capabilities(&caps)
        .await
        .expect("send capabilities");

    // Pre-SAS reports must not mutate shared state or reach the UI.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), event_rx.recv())
            .await
            .is_err(),
        "locked session must not emit video capabilities"
    );
    assert!(continuity.video_capabilities_for(fp).is_none());

    continuity.set_lan_video_prefs(
        fp,
        VideoSettings {
            codec: VIDEO_CODEC_H264,
            max_size: 1280,
            max_fps: 24,
            bitrate_kbps: 6_000,
        },
    );
    continuity.confirm_sas().await.expect("confirm_sas unlocks");

    let event = tokio::time::timeout(Duration::from_secs(5), event_rx.recv())
        .await
        .expect("capabilities event timeout")
        .expect("capabilities event");
    match event {
        LanEvent::VideoCapabilities(payload) => {
            assert_eq!(payload.fingerprint.as_deref(), Some(fp));
            assert_eq!(payload.codecs[0].codec, "h264");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(continuity.video_capabilities_for(fp), Some(caps));

    let frame = next_data_frame(&mut device.transport).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_VIDEO_SETTINGS);
    assert_eq!(
        VideoSettings::decode(&frame.payload).unwrap(),
        VideoSettings {
            codec: VIDEO_CODEC_H264,
            max_size: 1280,
            max_fps: 24,
            bitrate_kbps: 6_000,
        }
    );
    continuity.stop_lan().await;
}
