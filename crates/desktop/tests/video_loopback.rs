use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::pairing::{
    decode_pairing_message, encode_pairing_message, PairingCompanion, PairingMessage, Role,
};
use openmirror_core::session::EncryptedSession;
use openmirror_core::trust::{Endpoint, InMemoryTrustStore};
use openmirror_core::video::{
    decode_video_feedback, encode_video_packet, VideoPacket, VideoPacketType,
};
use openmirror_core::wire::{
    decode_control, encode_control, ControlEvent, Frame, FrameKind, NavAction,
};
use openmirror_desktop::host::{HostSession, HostStatus, Link};
use openmirror_desktop::link::TcpLink;
use rusty_h264::{Encoder, EncoderConfig, YuvFrame};

const NOW: u64 = 1_700_000_000;

fn video_packet(
    packet_type: VideoPacketType,
    keyframe: bool,
    sequence: u32,
    data: Vec<u8>,
) -> VideoPacket {
    VideoPacket {
        packet_type,
        keyframe,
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

fn split_nals(stream: &[u8]) -> Vec<Vec<u8>> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1 {
            starts.push((i, i + 3));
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

#[test]
fn tcp_loopback_video_decodes_ordered_recovers_loss_and_rotates_geometry() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let host_identity = KeyPair::generate();
    let host_public = host_identity.public();
    let mut session = HostSession::new(
        host_identity,
        Box::new(InMemoryTrustStore::new()),
        Endpoint {
            address: "127.0.0.1".into(),
            port,
        },
        NOW,
    )
    .unwrap();
    let client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (server, _) = listener.accept().unwrap();
    session.attach_link(Box::new(TcpLink::new(server).unwrap()));
    let mut client_link = TcpLink::new(client).unwrap();

    let companion_id = KeyPair::generate();
    let companion_public = companion_id.public();
    let mut companion =
        PairingCompanion::new(companion_id, session.qr_payload().clone(), NOW).unwrap();
    client_link
        .send_frame(&Frame {
            kind: FrameKind::Pairing,
            payload: encode_pairing_message(&PairingMessage::Hello(companion.hello())).unwrap(),
        })
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    let response_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host pairing response");
    let PairingMessage::Response(response) =
        decode_pairing_message(&response_frame.payload).unwrap()
    else {
        panic!("expected pairing response");
    };
    companion.handle_response(&response).unwrap();
    client_link
        .send_frame(&Frame {
            kind: FrameKind::Pairing,
            payload: encode_pairing_message(&PairingMessage::Confirm(
                companion.confirm_sas().unwrap(),
            ))
            .unwrap(),
        })
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    session.confirm_sas(NOW).unwrap();
    let confirm_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host confirm");
    let PairingMessage::Confirm(host_confirm) =
        decode_pairing_message(&confirm_frame.payload).unwrap()
    else {
        panic!("expected host confirm");
    };
    companion.handle_confirm(&host_confirm).unwrap();
    let capability_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host capability");
    assert_eq!(capability_frame.kind, FrameKind::Capability);
    let mut encrypted = EncryptedSession::new(companion.session_keys().unwrap(), Role::Companion);
    encrypted.open(&capability_frame).unwrap();
    assert_eq!(session.snapshot().status, HostStatus::Connected);
    let companion_trusted = companion
        .trusted_peer()
        .expect("companion pairing complete");
    assert_eq!(companion_trusted.public_key, host_public);
    assert_eq!(
        companion_trusted.endpoint,
        Some(Endpoint {
            address: "127.0.0.1".into(),
            port,
        })
    );
    let host_trusted = session.trusted_peers();
    assert_eq!(host_trusted.len(), 1);
    assert_eq!(host_trusted[0].public_key, companion_public);
    assert_eq!(host_trusted[0].paired_at, NOW);

    // Host -> Companion control crosses the loopback encrypted, never as plaintext.
    let control_event = ControlEvent::Nav(NavAction::Home);
    let control_plaintext = encode_control(&control_event).unwrap();
    session.send_control(control_event.clone(), NOW).unwrap();
    let control_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host control frame");
    assert_eq!(control_frame.kind, FrameKind::Control);
    assert!(
        !control_frame
            .payload
            .windows(control_plaintext.len())
            .any(|window| window == control_plaintext.as_slice()),
        "control plaintext leaked onto TCP loopback"
    );
    let opened_control = encrypted.open(&control_frame).unwrap();
    assert_eq!(
        decode_control(&opened_control.payload).unwrap(),
        control_event
    );

    let (config_bytes, frames) = h264_config_and_frames(4);
    let config = video_packet(VideoPacketType::Config, false, 0, config_bytes.clone());
    client_link
        .send_frame(&sealed_video(&mut encrypted, &config))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));

    // Ordered contiguous frames decode as they arrive, without backpressure feedback.
    let first = video_packet(VideoPacketType::Frame, true, 1, frames[0].clone());
    let second = video_packet(VideoPacketType::Frame, false, 2, frames[1].clone());
    client_link
        .send_frame(&sealed_video(&mut encrypted, &first))
        .unwrap();
    client_link
        .send_frame(&sealed_video(&mut encrypted, &second))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    let decoded = session.video_frame().expect("ordered frame decoded");
    assert_eq!(decoded.sequence, 2);
    assert_eq!(session.video_decode_errors(), 0);
    assert!(
        client_link
            .recv_frame(Duration::from_millis(20))
            .unwrap()
            .is_none(),
        "contiguous decode emits no recovery feedback"
    );

    // Sequence 3 is lost: stale state clears and VideoFeedback pressure requests a keyframe.
    let gap = video_packet(VideoPacketType::Frame, false, 4, frames[0].clone());
    client_link
        .send_frame(&sealed_video(&mut encrypted, &gap))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    assert!(session.video_frame().is_none(), "loss clears stale frame");
    let feedback_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host feedback after loss");
    assert_eq!(feedback_frame.kind, FrameKind::VideoFeedback);
    let feedback =
        decode_video_feedback(&encrypted.open(&feedback_frame).unwrap().payload).unwrap();
    assert!(feedback.pressure);
    assert!(feedback.dropped_frames >= 1);
    assert_eq!(feedback.decode_errors, 0);

    // A fresh IDR at the next sequence restores decoding.
    let recovery = video_packet(VideoPacketType::Frame, true, 5, frames[1].clone());
    client_link
        .send_frame(&sealed_video(&mut encrypted, &recovery))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    assert_eq!(session.video_frame().unwrap().sequence, 5);

    // Rotated Config clears the stale frame and requests a keyframe with zero error counters.
    let mut rotated_config = config;
    rotated_config.rotation_quarter_turns = 1;
    client_link
        .send_frame(&sealed_video(&mut encrypted, &rotated_config))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    assert!(
        session.video_frame().is_none(),
        "rotation clears stale frame"
    );
    let rotate_feedback_frame = client_link
        .recv_frame(Duration::from_millis(500))
        .unwrap()
        .expect("host feedback after rotation");
    let rotate_feedback =
        decode_video_feedback(&encrypted.open(&rotate_feedback_frame).unwrap().payload).unwrap();
    assert!(rotate_feedback.pressure);
    assert_eq!(rotate_feedback.dropped_frames, 0);
    assert_eq!(rotate_feedback.decode_errors, 0);

    // Deltas remain gated until the rotated IDR arrives.
    let mut gated_delta = video_packet(VideoPacketType::Frame, false, 6, frames[2].clone());
    gated_delta.rotation_quarter_turns = 1;
    client_link
        .send_frame(&sealed_video(&mut encrypted, &gated_delta))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    assert!(session.video_frame().is_none());
    let _ = client_link.recv_frame(Duration::from_millis(500));

    let mut rotated_idr = video_packet(VideoPacketType::Frame, true, 7, frames[2].clone());
    rotated_idr.rotation_quarter_turns = 1;
    client_link
        .send_frame(&sealed_video(&mut encrypted, &rotated_idr))
        .unwrap();
    session.poll(NOW, Duration::from_millis(50));
    let rotated = session.video_frame().expect("rotated keyframe decoded");
    assert_eq!(rotated.sequence, 7);
    assert_eq!(rotated.rotation_quarter_turns, 1);
    assert_eq!(rotated.width, 64);
    assert_eq!(rotated.height, 64);
}
