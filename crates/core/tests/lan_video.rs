// Phase 2 / #81: LAN video payload validation, loopback receive, and
// fail-closed bounds/auth gates shared with Android `LanVideo.kt`.

use std::net::SocketAddr;
use std::time::Duration;

use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::protocol::continuity::{
    VideoCapabilities, VideoCodecSupport, VideoSettings, CAPABILITY_VIDEO,
    FRAME_TYPE_VIDEO_CAPABILITIES, FRAME_TYPE_VIDEO_SETTINGS, STREAM_ID_HANDSHAKE, STREAM_ID_VIDEO,
};
use openmirror_core::protocol::frame::FrameType;
use openmirror_core::protocol::replay_guard::ReplayGuard;
use openmirror_core::transport::quic::framing::{open_frame, parse_envelope, seal_frame};
use openmirror_core::transport::quic::handshake::derive_keys;
use openmirror_core::transport::quic::{
    connect, QuicConfig, QuicServer, QuicTransport, QuicVideoFrame, LAN_VIDEO_FIXED_BYTES,
    LAN_VIDEO_MAX_DATA_BYTES, LAN_VIDEO_MAX_PAYLOAD_BYTES, VIDEO_CODEC_H264, VIDEO_CODEC_H265,
};
use openmirror_core::transport::Transport;
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

fn valid_frame() -> QuicVideoFrame {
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

async fn pair_with_caps(
    device_caps: u32,
    client_caps: u32,
    trusted: bool,
) -> (QuicTransport, QuicTransport) {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let mut device_config = QuicConfig::new(device_identity.clone(), "phone");
    device_config.capabilities = device_caps;
    if trusted {
        device_config.expected_peer = Some(client_identity.public().0);
    }
    let server = QuicServer::bind("127.0.0.1:0".parse().unwrap(), device_config).expect("bind");
    let addr: SocketAddr = server.local_addr().expect("addr");

    let mut client_config = QuicConfig::new(client_identity.clone(), "desktop");
    client_config.capabilities = client_caps;
    if trusted {
        client_config.expected_peer = Some(device_identity.public().0);
    }

    let accept = tokio::spawn(async move { server.accept().await });
    let client = timeout(WAIT, connect(addr, client_config))
        .await
        .expect("connect timeout")
        .expect("connect");
    let device = timeout(WAIT, accept)
        .await
        .expect("accept timeout")
        .expect("accept task")
        .expect("accept");
    (client, device)
}

#[test]
fn video_encode_matches_android_bincode_layout_and_roundtrips() {
    let frame = valid_frame();
    let encoded = frame.encode().expect("encode");
    assert_eq!(encoded.len(), LAN_VIDEO_FIXED_BYTES + frame.data.len());
    let mut expected = Vec::new();
    expected.extend_from_slice(&7u64.to_le_bytes());
    expected.extend_from_slice(&42u64.to_le_bytes());
    expected.push(0);
    expected.push(1);
    expected.extend_from_slice(&1080u32.to_le_bytes());
    expected.extend_from_slice(&2400u32.to_le_bytes());
    expected.extend_from_slice(&4u64.to_le_bytes());
    expected.extend_from_slice(&[1, 2, 3, 4]);
    assert_eq!(encoded, expected);
    assert_eq!(QuicVideoFrame::decode(&encoded).expect("decode"), frame);

    let h265 = QuicVideoFrame {
        codec: VIDEO_CODEC_H265,
        ..frame.clone()
    };
    let encoded_h265 = h265.encode().expect("encode h265");
    assert_eq!(encoded_h265[16], VIDEO_CODEC_H265);
    assert_eq!(
        QuicVideoFrame::decode(&encoded_h265).expect("decode h265"),
        h265
    );
}

#[test]
fn video_decode_and_encode_fail_closed_on_hostile_fields_and_bounds() {
    let base = valid_frame();
    for bad in [
        QuicVideoFrame {
            codec: 2,
            ..base.clone()
        },
        QuicVideoFrame {
            codec: 255,
            ..base.clone()
        },
        QuicVideoFrame {
            width: 0,
            ..base.clone()
        },
        QuicVideoFrame {
            height: 0,
            ..base.clone()
        },
        QuicVideoFrame {
            data: Vec::new(),
            ..base.clone()
        },
        QuicVideoFrame {
            data: vec![0; LAN_VIDEO_MAX_DATA_BYTES + 1],
            ..base.clone()
        },
    ] {
        assert!(bad.validate().is_err(), "invalid frame accepted: {bad:?}");
        assert!(bad.encode().is_err(), "invalid frame encoded: {bad:?}");
    }

    let encoded = base.encode().unwrap();
    assert!(QuicVideoFrame::decode(&encoded[..LAN_VIDEO_FIXED_BYTES]).is_err());
    let mut trailing = encoded.clone();
    trailing.push(9);
    assert!(QuicVideoFrame::decode(&trailing).is_err());
    let mut bad_bool = encoded.clone();
    bad_bool[17] = 2;
    assert!(QuicVideoFrame::decode(&bad_bool).is_err());
    let mut truncated_data = encoded.clone();
    truncated_data.pop();
    assert!(QuicVideoFrame::decode(&truncated_data).is_err());
    let mut absurd_len = encoded.clone();
    absurd_len[26..34].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(QuicVideoFrame::decode(&absurd_len).is_err());
    assert!(QuicVideoFrame::decode(&vec![0; LAN_VIDEO_MAX_PAYLOAD_BYTES + 1]).is_err());

    // The exact max data size is allowed (payload is still within the 4 MiB envelope).
    let max_frame = QuicVideoFrame {
        data: vec![0xAB; LAN_VIDEO_MAX_DATA_BYTES],
        ..base
    };
    assert_eq!(
        max_frame.encode().unwrap().len(),
        LAN_VIDEO_MAX_PAYLOAD_BYTES
    );
    assert_eq!(
        QuicVideoFrame::decode(&max_frame.encode().unwrap()).unwrap(),
        max_frame
    );
}

#[tokio::test]
async fn loopback_video_roundtrips_and_rejects_invalid_or_unnegotiated_sends() {
    let (mut desktop, device) = pair_with_caps(CAPABILITY_VIDEO, CAPABILITY_VIDEO, true).await;

    let frame = valid_frame();
    device.send_video(&frame).await.expect("send valid video");
    let (seq, timestamp, width, height, keyframe, data) = timeout(WAIT, desktop.read_video_frame())
        .await
        .expect("video timeout")
        .expect("video frame");
    assert_eq!((seq, timestamp), (7, 42));
    assert_eq!((width, height), (1080, 2400));
    assert!(keyframe);
    assert_eq!(data, vec![1, 2, 3, 4]);

    // Oversized / malformed sends are rejected before framing.
    for bad in [
        QuicVideoFrame {
            codec: 2,
            ..frame.clone()
        },
        QuicVideoFrame {
            width: 0,
            ..frame.clone()
        },
        QuicVideoFrame {
            height: 0,
            ..frame.clone()
        },
        QuicVideoFrame {
            data: Vec::new(),
            ..frame.clone()
        },
        QuicVideoFrame {
            data: vec![0; LAN_VIDEO_MAX_DATA_BYTES + 1],
            ..frame.clone()
        },
    ] {
        assert!(device.send_video(&bad).await.is_err());
    }

    // Unnegotiated video capability fails closed on send.
    let (desktop_no_video, _device_no_video) = pair_with_caps(CAPABILITY_VIDEO, 0, true).await;
    assert!(desktop_no_video.send_video(&frame).await.is_err());

    // First pairing stays locked until SAS confirmation.
    let (mut locked_desktop, mut locked_device) =
        pair_with_caps(CAPABILITY_VIDEO, CAPABILITY_VIDEO, false).await;
    assert!(locked_device.send_video(&frame).await.is_err());
    locked_device.confirm_sas().await.expect("device confirm");
    locked_desktop.confirm_sas().await.expect("desktop confirm");
    locked_device
        .send_video(&frame)
        .await
        .expect("video after SAS");
    timeout(WAIT, locked_desktop.read_video_frame())
        .await
        .expect("video timeout")
        .expect("video after SAS");
}

#[tokio::test]
async fn video_capabilities_and_settings_exchange_on_stream_zero() {
    let (mut desktop, mut device) = pair_with_caps(CAPABILITY_VIDEO, CAPABILITY_VIDEO, true).await;
    let capabilities = VideoCapabilities {
        codecs: vec![
            VideoCodecSupport {
                codec: VIDEO_CODEC_H264,
                max_width: 1920,
                max_height: 1080,
                max_fps: 60,
                min_bitrate_kbps: 1_000,
                max_bitrate_kbps: 25_000,
            },
            VideoCodecSupport {
                codec: VIDEO_CODEC_H265,
                max_width: 3840,
                max_height: 2160,
                max_fps: 60,
                min_bitrate_kbps: 1_000,
                max_bitrate_kbps: 25_000,
            },
        ],
    };
    device
        .send_video_capabilities(&capabilities)
        .await
        .expect("send video capabilities");
    let frame = timeout(WAIT, desktop.recv())
        .await
        .expect("capabilities timeout")
        .expect("capabilities frame");
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_VIDEO_CAPABILITIES);
    assert_eq!(
        VideoCapabilities::decode(&frame.payload).unwrap(),
        capabilities
    );

    let settings = VideoSettings {
        codec: VIDEO_CODEC_H265,
        max_size: 1920,
        max_fps: 60,
        bitrate_kbps: 12_000,
    };
    desktop
        .send_video_settings(&settings)
        .await
        .expect("send video settings");
    let frame = timeout(WAIT, device.recv())
        .await
        .expect("settings timeout")
        .expect("settings frame");
    assert_eq!(frame.stream_id, STREAM_ID_HANDSHAKE);
    assert_eq!(frame.frame_type, FRAME_TYPE_VIDEO_SETTINGS);
    assert_eq!(VideoSettings::decode(&frame.payload).unwrap(), settings);

    let bad = VideoSettings {
        codec: 2,
        ..settings
    };
    assert!(desktop.send_video_settings(&bad).await.is_err());
}

#[tokio::test]
async fn sealed_video_frames_reject_tamper_replay_wrong_channel_and_wrong_key() {
    let device_identity = KeyPair::generate();
    let client_identity = KeyPair::generate();
    let stranger_identity = KeyPair::generate();
    let client_keys = derive_keys(&client_identity, &device_identity.public().0, true).unwrap();
    let device_keys = derive_keys(&device_identity, &client_identity.public().0, false).unwrap();
    let stranger_keys =
        derive_keys(&stranger_identity, &client_identity.public().0, false).unwrap();

    let payload = valid_frame().encode().unwrap();
    let sealed = seal_frame(
        FrameType::VideoFrame as u32,
        0,
        STREAM_ID_VIDEO,
        &device_keys.tx,
        &payload,
    )
    .expect("seal video");

    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    let envelope = parse_envelope(&tampered).expect("header intact");
    assert!(open_frame(
        &envelope,
        STREAM_ID_VIDEO,
        &client_keys.rx,
        &mut ReplayGuard::new()
    )
    .is_err());

    let envelope = parse_envelope(&sealed).unwrap();
    let mut guard = ReplayGuard::new();
    let opened = open_frame(&envelope, STREAM_ID_VIDEO, &client_keys.rx, &mut guard)
        .expect("authentic video opens");
    assert_eq!(QuicVideoFrame::decode(&opened).unwrap(), valid_frame());
    assert!(open_frame(&envelope, STREAM_ID_VIDEO, &client_keys.rx, &mut guard).is_err());

    assert!(open_frame(&envelope, 4, &client_keys.rx, &mut ReplayGuard::new()).is_err());
    assert!(open_frame(
        &envelope,
        STREAM_ID_VIDEO,
        &stranger_keys.rx,
        &mut ReplayGuard::new()
    )
    .is_err());
}
