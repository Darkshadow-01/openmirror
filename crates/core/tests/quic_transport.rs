// Phase 2b QUIC transport integration tests over loopback UDP. The server side
// is the fake device peer; both sides run the real handshake, framing and
// encryption code.

use std::net::SocketAddr;
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::protocol::continuity::*;
use openmirror_core::protocol::control::{
    parse_clipboard_event, ControlEvent, KeyAction, KeyEvent, ScrollEvent,
};
use openmirror_core::transport::quic::{
    connect, IncomingFrame, QuicConfig, QuicServer, QuicTransport, QuicVideoFrame,
};
use openmirror_core::transport::{BitrateHint, Transport};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

fn bind_device(config: QuicConfig) -> (QuicServer, SocketAddr) {
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), config).expect("bind");
    let addr = server.local_addr().expect("addr");
    (server, addr)
}

async fn pair_with_caps(
    device_caps: u32,
    client_caps: u32,
    trusted: bool,
) -> (QuicTransport, QuicTransport, KeyPair, KeyPair) {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity.clone(), "phone");
    device_config.capabilities = device_caps;
    if trusted {
        device_config.expected_peer = Some(client_identity.public().0);
    }
    let (server, addr) = bind_device(device_config);

    let mut client_config = QuicConfig::new(client_identity.clone(), "desktop");
    client_config.capabilities = client_caps;
    if trusted {
        client_config.expected_peer = Some(device_identity.public().0);
    }

    let accept = tokio::spawn(async move { server.accept().await });
    let client = timeout(WAIT, connect(addr, client_config))
        .await
        .expect("client connect timed out")
        .expect("client connect");
    let device = timeout(WAIT, accept)
        .await
        .expect("accept timed out")
        .expect("accept task")
        .expect("device accept");
    (client, device, client_identity, device_identity)
}

async fn pair(trusted: bool) -> (QuicTransport, QuicTransport, KeyPair, KeyPair) {
    pair_with_caps(KNOWN_CAPABILITIES, KNOWN_CAPABILITIES, trusted).await
}

async fn next(transport: &mut QuicTransport) -> IncomingFrame {
    timeout(WAIT, transport.recv())
        .await
        .expect("recv timed out")
        .expect("recv")
}

#[tokio::test]
async fn loopback_handshake_matches_sas_and_intersects_capabilities() {
    let (client, device, client_identity, device_identity) = pair_with_caps(
        CAPABILITY_VIDEO | CAPABILITY_CONTROL | CAPABILITY_CLIPBOARD,
        CAPABILITY_VIDEO | CAPABILITY_CONTROL | CAPABILITY_AUDIO,
        true,
    )
    .await;

    assert_eq!(client.sas(), device.sas());
    assert_eq!(client.sas().split(' ').count(), 6);
    assert_eq!(client.capabilities(), CAPABILITY_VIDEO | CAPABILITY_CONTROL);
    assert_eq!(device.capabilities(), CAPABILITY_VIDEO | CAPABILITY_CONTROL);
    assert_eq!(client.peer_identity(), device_identity.public().0);
    assert_eq!(device.peer_identity(), client_identity.public().0);
    assert_eq!(client.peer_pubkey(), Some(device_identity.public().0));
    assert!(!client.is_first_pairing());
    assert!(client.is_connected());
}

#[tokio::test]
async fn loopback_control_and_video_streams() {
    let (mut client, mut device, _, _) = pair(true).await;

    client
        .send_control(&ControlEvent::Key(KeyEvent {
            keycode: 65,
            action: KeyAction::Down,
            character: Some('A'),
            modifiers: 0,
            timestamp_us: 123,
        }))
        .await
        .expect("send control");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_INPUT_CONTROL);
    let event: ControlEvent = bincode::deserialize(&frame.payload).unwrap();
    assert_eq!(
        event,
        ControlEvent::Key(KeyEvent {
            keycode: 65,
            action: KeyAction::Down,
            character: Some('A'),
            modifiers: 0,
            timestamp_us: 123,
        })
    );

    device
        .send_video(&QuicVideoFrame {
            seq: 7,
            timestamp_us: 42,
            codec: 0,
            is_keyframe: true,
            width: 1080,
            height: 2400,
            data: vec![1, 2, 3, 4],
        })
        .await
        .expect("send video");
    let (seq, timestamp, width, height, keyframe, data) = timeout(WAIT, client.read_video_frame())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(seq, 7);
    assert_eq!(timestamp, 42);
    assert_eq!((width, height), (1080, 2400));
    assert!(keyframe);
    assert_eq!(data, vec![1, 2, 3, 4]);
}

#[tokio::test]
async fn loopback_clipboard_notifications_heartbeat_and_abr() {
    let (mut client, mut device, _, _) = pair(true).await;

    client
        .send_clipboard("hello mirror")
        .await
        .expect("clipboard");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_CLIPBOARD);
    assert_eq!(
        parse_clipboard_event(&frame.payload).unwrap(),
        "hello mirror"
    );

    let notification = NotificationMessage {
        id: 9,
        app_name: "Messages".into(),
        title: "Alice".into(),
        body: "hi".into(),
        timestamp_ms: 1,
        supports_quick_reply: true,
        icon: None,
    };
    device
        .send_notification(&notification)
        .await
        .expect("notification");
    let frame = next(&mut client).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_NOTIFICATION);
    assert_eq!(frame.stream_id, STREAM_ID_NOTIFICATIONS);
    assert_eq!(
        NotificationMessage::decode(&frame.payload).unwrap(),
        notification
    );

    client.send_heartbeat().await.expect("heartbeat");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_HEARTBEAT);
    let heartbeat = Heartbeat::decode(&frame.payload).unwrap();
    assert_eq!(heartbeat.seq, 0);

    client
        .send_audio(&AudioFrame {
            seq: 1,
            timestamp_us: 20_000,
            sample_rate_hz: AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels: 1,
            opus: vec![0xF8, 0xFF, 0xFE],
        })
        .await
        .expect("audio");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_AUDIO);
    assert_eq!(
        AudioFrame::decode(&frame.payload).unwrap().opus,
        vec![0xF8, 0xFF, 0xFE]
    );

    device
        .send_notification_reply(&QuickReply {
            notification_id: 9,
            text: "on my way".into(),
        })
        .await
        .expect("reply");
    let frame = next(&mut client).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_NOTIFICATION_REPLY);
    assert_eq!(
        QuickReply::decode(&frame.payload).unwrap().text,
        "on my way"
    );

    client
        .send_bitrate_hint(BitrateHint {
            max_bitrate_bps: 8_000_000,
        })
        .await
        .expect("abr");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_ABR_FEEDBACK);
    let feedback = AbrFeedback::decode(&frame.payload).unwrap();
    assert_eq!(feedback.target_bitrate_kbps, 8_000);

    let ack = HandoffAck {
        session_id: 42,
        transport: HandoffTransport::Lan,
        accepted: true,
    };
    client.send_handoff_ack(&ack).await.expect("handoff ack");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_HANDOFF_ACK);
    assert_eq!(HandoffAck::decode(&frame.payload).unwrap(), ack);
}

#[tokio::test]
async fn loopback_file_transfer_stream() {
    let (mut client, mut device, _, _) = pair(true).await;
    let header = FileTransferHeader {
        transfer_id: 1,
        file_name: "photo.png".into(),
        total_size: 4,
        chunk_size: FILE_CHUNK_DEFAULT_BYTES as u32,
        resume_offset: 0,
        sha256: [7; FILE_SHA256_LEN],
    };
    client.send_file_header(&header).await.expect("header");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_TRANSFER_HEADER);
    assert_eq!(FileTransferHeader::decode(&frame.payload).unwrap(), header);

    let chunk = FileChunk {
        transfer_id: 1,
        offset: 0,
        data: vec![9, 8, 7, 6],
    };
    client.send_file_chunk(&chunk).await.expect("chunk");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_CHUNK);
    assert_eq!(FileChunk::decode(&frame.payload).unwrap(), chunk);

    device
        .send_file_resume(&FileResume {
            transfer_id: 1,
            next_offset: 4,
        })
        .await
        .expect("resume");
    let frame = next(&mut client).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_RESUME);
    assert_eq!(FileResume::decode(&frame.payload).unwrap().next_offset, 4);

    client
        .send_file_hash(&FileHashHeader {
            transfer_id: 1,
            offset: 4,
            sha256: [7; FILE_SHA256_LEN],
        })
        .await
        .expect("hash");
    let frame = next(&mut device).await;
    assert_eq!(frame.frame_type, FRAME_TYPE_FILE_HASH);
}

#[tokio::test]
async fn first_pairing_blocks_data_channels_until_sas_confirmed() {
    let (mut client, mut device, _, _) = pair(false).await;
    assert!(client.is_first_pairing());
    assert!(device.is_first_pairing());
    let scroll = ControlEvent::Scroll(ScrollEvent {
        hscroll: 0.0,
        vscroll: 1.0,
        timestamp_us: 0,
    });
    assert!(client.send_control(&scroll).await.is_err());

    // Both peers confirm the SAS; the device first so it accepts the streams
    // the desktop opens on confirmation.
    device.confirm_sas().await.expect("device confirm");
    client.confirm_sas().await.expect("client confirm");
    assert!(!client.is_first_pairing());
    assert!(!device.is_first_pairing());

    client
        .send_control(&scroll)
        .await
        .expect("control after SAS");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_INPUT_CONTROL);
}

#[tokio::test]
async fn tofu_mismatch_fails_the_connection() {
    let device_identity = KeyPair::generate();
    let server = QuicServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        QuicConfig::new(device_identity.clone(), "phone"),
    )
    .expect("bind");
    let addr = server.local_addr().unwrap();
    let mut client_config = QuicConfig::new(KeyPair::generate(), "desktop");
    client_config.expected_peer = Some(KeyPair::generate().public().0);

    let accept = tokio::spawn(async move { server.accept().await });
    let result = timeout(WAIT, connect(addr, client_config))
        .await
        .expect("connect timed out");
    assert!(result.is_err(), "TOFU mismatch must fail closed");
    let _ = timeout(WAIT, accept).await;
}

#[tokio::test]
async fn capability_gating_rejects_unnegotiated_streams() {
    let (client, _device, _, _) = pair_with_caps(CAPABILITY_VIDEO, CAPABILITY_VIDEO, true).await;
    assert!(client.send_clipboard("nope").await.is_err());
    assert!(client
        .send_notification(&NotificationMessage {
            id: 1,
            app_name: "a".into(),
            title: String::new(),
            body: String::new(),
            timestamp_ms: 0,
            supports_quick_reply: false,
            icon: None,
        })
        .await
        .is_err());
    assert!(client
        .send_control(&ControlEvent::Scroll(ScrollEvent {
            hscroll: 0.0,
            vscroll: 1.0,
            timestamp_us: 0,
        }))
        .await
        .is_err());
    assert!(client
        .send_audio(&AudioFrame {
            seq: 0,
            timestamp_us: 0,
            sample_rate_hz: AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels: 1,
            opus: vec![0],
        })
        .await
        .is_err());
}

#[tokio::test]
async fn disconnect_is_reported() {
    let (mut client, _, _, _) = pair(true).await;
    client.disconnect();
    assert!(!client.is_connected());
}

#[tokio::test]
async fn loopback_heartbeat_and_abr_feedback_travel_on_stream_zero() {
    let (mut client, mut device, _, _) = pair(true).await;

    let seq = client.send_heartbeat_seq().await.expect("send heartbeat");
    let frame = next(&mut device).await;
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_HEARTBEAT);
    let heartbeat = Heartbeat::decode(&frame.payload).expect("heartbeat decode");
    assert_eq!(heartbeat.seq, seq);
    assert_eq!(heartbeat.reply_to, None);

    device
        .send_heartbeat_reply(heartbeat.seq)
        .await
        .expect("heartbeat reply");
    let reply_frame = next(&mut client).await;
    assert_eq!(reply_frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(reply_frame.frame_type, FRAME_TYPE_HEARTBEAT);
    let reply = Heartbeat::decode(&reply_frame.payload).expect("reply decode");
    assert_eq!(reply.reply_to, Some(seq));

    let feedback = AbrFeedback {
        seq: 7,
        rtt_us: 12_000,
        decode_p50_us: 900,
        target_bitrate_kbps: 8_000,
    };
    client.send_abr_feedback(&feedback).await.expect("send abr");
    let abr_frame = next(&mut device).await;
    assert_eq!(abr_frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(abr_frame.frame_type, FRAME_TYPE_ABR_FEEDBACK);
    assert_eq!(AbrFeedback::decode(&abr_frame.payload).unwrap(), feedback);
}
