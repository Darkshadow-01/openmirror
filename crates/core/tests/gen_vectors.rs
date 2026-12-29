#![recursion_limit = "256"]

use std::path::Path;

use base64::Engine;
use openmirror_core::audio::abr::ABR_START_KBPS;
use openmirror_core::crypto::aead::{encrypt, Ciphertext, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::compute_combined_fingerprint;
use openmirror_core::crypto::kdf::{derive_session_keys, EncryptionKey};
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::crypto::sas::fingerprint_to_sas_string;
use openmirror_core::discovery::qr_pairing::{
    pairing_ack_payload, QrPairingOffer, QrPairingProof, QR_PAIRING_SECRET_BYTES,
};
use openmirror_core::protocol::continuity::{
    AbrFeedback, AudioFrame, CapabilityNegotiation, FileChunk, FileHashHeader, FileResume,
    FileTransferHeader, Heartbeat, NotificationMessage, QuickReply as QuickReplyFrame,
    VideoCapabilities, VideoCodecSupport, VideoSettings, AUDIO_OPUS_SAMPLE_RATE_HZ,
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO, FILE_CHUNK_DEFAULT_BYTES, FILE_SHA256_LEN,
    PROTOCOL_VERSION, VIDEO_CODEC_H264, VIDEO_CODEC_H265,
};
use openmirror_core::protocol::control::{
    parse_multi_touch_event, validate_multi_touch_event, ClipboardEvent, ControlEvent,
    MultiTouchEvent, TouchAction, TouchEvent, TouchPointer,
};
use openmirror_core::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::FrameDecoder;
use openmirror_core::transport::common::{
    build_control_frame, build_session_info_frame, CONTROL_AAD, CONTROL_STREAM_ID,
    SESSION_INFO_FRAME_TYPE,
};
use openmirror_core::transport::file_transfer::FILE_TRANSFER_MAX_BYTES;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct AeadVector {
    plaintext_base64: String,
    aad_base64: String,
    nonce_hex: String,
    ciphertext_data_base64: String,
    ciphertext_tag_hex: String,
}

#[derive(Serialize, Deserialize)]
struct CryptoVector {
    alice_private_hex: String,
    alice_public_base64: String,
    bob_private_hex: String,
    bob_public_base64: String,
    shared_secret_base64: String,
    d2s_key_base64: String,
    s2d_key_base64: String,
    combined_fingerprint_hex: String,
    sas_words: String,
    android_sas_hex: String,
    aead_encrypt: AeadVector,
    /// G0: full wire bytes of one canonical video frame: [4B LE len][bincode Frame].
    video_frame_wire_hex: String,
    /// G0: full wire bytes of one canonical desktop→device control frame.
    control_frame_wire_hex: String,
    /// G0: bincode plaintext inside control_frame_wire_hex (a Touch event).
    control_plaintext_base64: String,
    /// G1: full wire bytes of one canonical session-info frame (frame_type 0x05).
    session_info_frame_wire_hex: String,
    /// G1: raw display-name bytes inside session_info_frame_wire_hex.
    session_info_plaintext_base64: String,
    /// Phase 2a: bincode plaintext of ControlEvent::Clipboard variant 5.
    clipboard_plaintext_base64: String,
    /// #96: bincode plaintext of ControlEvent::MultiTouch variant 7.
    multi_touch_plaintext_base64: String,
    /// Phase 2a message payloads (bincode bytes from the real Rust writers).
    audio_opus_frame_hex: String,
    notification_frame_hex: String,
    quick_reply_hex: String,
    file_transfer_header_hex: String,
    file_chunk_hex: String,
    file_resume_hex: String,
    file_hash_hex: String,
    capability_negotiation_hex: String,
    heartbeat_hex: String,
    abr_feedback_hex: String,
    /// #100 video capability/settings payloads (bincode bytes from Rust writers).
    video_capabilities_hex: String,
    video_settings_hex: String,
    /// QR LAN pairing URI (openmirror://pair?...) for deterministic identities.
    qr_pairing_uri: String,
    /// Stream-0 pairing proof payload `[1B version=1][32B HMAC-SHA256]` as hex.
    qr_pairing_proof_hex: String,
    /// Stream-0 pairing ack payload `[1B version=1]` as hex.
    qr_pairing_ack_hex: String,
}

fn make_deterministic_keypair(seed: &[u8; 32]) -> KeyPair {
    KeyPair::from_private_bytes(*seed)
}

/// Canonical video frame wire bytes: [4B LE len][bincode Frame].
///
/// Fixed values so both Android APKs can assert their frame builders
/// byte-for-byte against what Rust `bincode::serialize` produces (G0).
fn canonical_video_wire() -> Vec<u8> {
    let frame = Frame {
        frame_type: FrameType::VideoFrame,
        seq: 1,
        timestamp_us: 33_333,
        stream_id: 1,
        payload: FramePayload::Video(VideoFrame {
            seq: 1,
            timestamp_us: 33_333,
            codec: 0,
            is_keyframe: true,
            width: 1920,
            height: 1080,
            data: Ciphertext {
                data: vec![0xAA, 0xBB, 0xCC],
                tag: [0x11; 16],
            },
        }),
    };
    let payload = bincode::serialize(&frame).expect("serialize video frame");
    let mut wire = Vec::with_capacity(4 + payload.len());
    wire.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    wire.extend_from_slice(&payload);
    wire
}

/// Canonical desktop→device control wire bytes plus their bincode plaintext.
///
/// Built through the real [`build_control_frame`] so the vector tracks the
/// production writer; seq=1, epoch=0, stream=CONTROL_STREAM_ID.
fn canonical_control_wire(d2s: &EncryptionKey) -> (Vec<u8>, Vec<u8>) {
    let event = ControlEvent::Touch(TouchEvent {
        pointer_id: 1,
        action: TouchAction::Down,
        x: 100.0,
        y: 200.0,
        pressure: 1.0,
        timestamp_us: 12_345,
    });
    let plaintext = bincode::serialize(&event).expect("serialize touch event");
    let nonce = Nonce::from_seq_and_stream(1, CONTROL_STREAM_ID);
    let ciphertext = encrypt(d2s, &nonce, CONTROL_AAD, &plaintext).expect("encrypt control");
    (build_control_frame(&ciphertext, 1, 0), plaintext)
}

/// Canonical desktop→device session-info wire bytes plus the raw display name
/// inside them (G1). Built through the real [`build_session_info_frame`];
/// seq=1, epoch=0, stream=CONTROL_STREAM_ID — same envelope as control.
fn canonical_session_info_wire(d2s: &EncryptionKey) -> (Vec<u8>, Vec<u8>) {
    let name = b"Rust Vector Desktop";
    let nonce = Nonce::from_seq_and_stream(1, CONTROL_STREAM_ID);
    let ciphertext = encrypt(d2s, &nonce, CONTROL_AAD, name).expect("encrypt session-info");
    (build_session_info_frame(&ciphertext, 1, 0), name.to_vec())
}

/// Phase 2a canonical payloads: one fixed value per new message type, each
/// produced through the real Rust `encode()` writer (validate + bincode).
struct Phase2Vectors {
    clipboard: Vec<u8>,
    multi_touch: Vec<u8>,
    audio_opus_frame_hex: Vec<u8>,
    notification_frame_hex: Vec<u8>,
    quick_reply_hex: Vec<u8>,
    file_transfer_header_hex: Vec<u8>,
    file_chunk_hex: Vec<u8>,
    file_resume_hex: Vec<u8>,
    file_hash_hex: Vec<u8>,
    capability_negotiation_hex: Vec<u8>,
    heartbeat_hex: Vec<u8>,
    abr_feedback_hex: Vec<u8>,
    video_capabilities_hex: Vec<u8>,
    video_settings_hex: Vec<u8>,
}

fn canonical_audio_frame() -> AudioFrame {
    AudioFrame {
        seq: 7,
        timestamp_us: 140_000,
        sample_rate_hz: AUDIO_OPUS_SAMPLE_RATE_HZ,
        channels: 1,
        opus: vec![0x4F, 0x70, 0x75, 0x73, 0x01, 0x02, 0x03],
    }
}

fn canonical_notification() -> NotificationMessage {
    NotificationMessage {
        id: 42,
        app_name: "Messages".into(),
        title: "Alice".into(),
        body: "Hello — 你好".into(),
        timestamp_ms: 1_700_000_000_000,
        supports_quick_reply: true,
        icon: Some(vec![0x89, 0x50, 0x4E, 0x47]),
    }
}

fn canonical_file_header() -> FileTransferHeader {
    FileTransferHeader {
        transfer_id: 9,
        file_name: "report-2026.pdf".into(),
        total_size: 1_048_576,
        chunk_size: FILE_CHUNK_DEFAULT_BYTES as u32,
        resume_offset: 262_144,
        sha256: [0xAB; FILE_SHA256_LEN],
    }
}

fn canonical_multi_touch_event() -> MultiTouchEvent {
    MultiTouchEvent {
        pointers: vec![
            TouchPointer {
                pointer_id: 0,
                action: TouchAction::Move,
                x: 100.0,
                y: 200.0,
                pressure: 0.75,
            },
            TouchPointer {
                pointer_id: 1,
                action: TouchAction::Move,
                x: 300.0,
                y: 400.0,
                pressure: 0.5,
            },
        ],
        timestamp_us: 123_456,
    }
}

fn canonical_phase2_vectors() -> Phase2Vectors {
    let clipboard = bincode::serialize(&ControlEvent::Clipboard(ClipboardEvent {
        text: "OpenMirror — héllo 🚀".into(),
    }))
    .expect("serialize clipboard event");
    let multi_touch_event = canonical_multi_touch_event();
    validate_multi_touch_event(&multi_touch_event).expect("validate multi-touch vector");
    let multi_touch = bincode::serialize(&ControlEvent::MultiTouch(multi_touch_event))
        .expect("serialize multi-touch event");
    Phase2Vectors {
        clipboard,
        multi_touch,
        audio_opus_frame_hex: canonical_audio_frame().encode().expect("encode audio"),
        notification_frame_hex: canonical_notification()
            .encode()
            .expect("encode notification"),
        quick_reply_hex: QuickReplyFrame {
            notification_id: 42,
            text: "On my way".into(),
        }
        .encode()
        .expect("encode quick reply"),
        file_transfer_header_hex: canonical_file_header()
            .encode()
            .expect("encode file header"),
        file_chunk_hex: FileChunk {
            transfer_id: 9,
            offset: 0,
            data: vec![0xDE, 0xAD, 0xBE, 0xEF],
        }
        .encode()
        .expect("encode file chunk"),
        file_resume_hex: FileResume {
            transfer_id: 9,
            next_offset: 65_536,
        }
        .encode()
        .expect("encode file resume"),
        file_hash_hex: FileHashHeader {
            transfer_id: 9,
            offset: 1_048_576,
            sha256: [0xCD; FILE_SHA256_LEN],
        }
        .encode()
        .expect("encode file hash"),
        capability_negotiation_hex: CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: CAPABILITY_VIDEO
                | CAPABILITY_AUDIO
                | CAPABILITY_CONTROL
                | CAPABILITY_CLIPBOARD
                | CAPABILITY_NOTIFICATIONS
                | CAPABILITY_FILE_TRANSFER,
            display_name: "Workstation".into(),
        }
        .encode()
        .expect("encode capability negotiation"),
        heartbeat_hex: Heartbeat {
            seq: 11,
            timestamp_us: 123_456_789,
            reply_to: Some(10),
        }
        .encode()
        .expect("encode heartbeat"),
        abr_feedback_hex: AbrFeedback {
            seq: 12,
            rtt_us: 15_000,
            decode_p50_us: 8_000,
            target_bitrate_kbps: 12_000,
        }
        .encode()
        .expect("encode ABR feedback"),
        video_capabilities_hex: VideoCapabilities {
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
        }
        .encode()
        .expect("encode video capabilities"),
        video_settings_hex: VideoSettings {
            codec: VIDEO_CODEC_H265,
            max_size: 1920,
            max_fps: 60,
            bitrate_kbps: 12_000,
        }
        .encode()
        .expect("encode video settings"),
    }
}

/// Canonical cross-language wire constants, emitted as data so the Android
/// mirror is checked against values instead of Kotlin source text.
fn canonical_wire_constants() -> serde_json::Value {
    use openmirror_core::protocol::continuity::*;
    use openmirror_core::protocol::control::{
        CLIPBOARD_TEXT_MAX_BYTES, DEVICE_CONTROL_VARIANT, INPUT_MODE_VARIANT,
        MULTI_TOUCH_MAX_POINTERS, MULTI_TOUCH_MAX_POINTER_ID, MULTI_TOUCH_VARIANT,
        RELATIVE_MOUSE_VARIANT, TEXT_INPUT_MAX_BYTES,
    };
    use openmirror_core::protocol::frame::{SESSION_INFO_FRAME_TYPE, SESSION_INFO_MAX_BYTES};
    use openmirror_core::transport::adb::INJECTOR_TOKEN_BYTES;

    serde_json::json!({
        "SESSION_INFO_FRAME_TYPE": SESSION_INFO_FRAME_TYPE,
        "SESSION_INFO_MAX_BYTES": SESSION_INFO_MAX_BYTES,
        "CLIPBOARD_TEXT_MAX_BYTES": CLIPBOARD_TEXT_MAX_BYTES,
        "TEXT_INPUT_MAX_BYTES": TEXT_INPUT_MAX_BYTES,
        "MULTI_TOUCH_VARIANT": MULTI_TOUCH_VARIANT,
        "DEVICE_CONTROL_VARIANT": DEVICE_CONTROL_VARIANT,
        "INPUT_MODE_VARIANT": INPUT_MODE_VARIANT,
        "RELATIVE_MOUSE_VARIANT": RELATIVE_MOUSE_VARIANT,
        "MULTI_TOUCH_MAX_POINTERS": MULTI_TOUCH_MAX_POINTERS,
        "MULTI_TOUCH_MAX_POINTER_ID": MULTI_TOUCH_MAX_POINTER_ID,
        "FRAME_TYPE_AUDIO": FRAME_TYPE_AUDIO,
        "FRAME_TYPE_NOTIFICATION": FRAME_TYPE_NOTIFICATION,
        "FRAME_TYPE_NOTIFICATION_REPLY": FRAME_TYPE_NOTIFICATION_REPLY,
        "FRAME_TYPE_FILE_TRANSFER_HEADER": FRAME_TYPE_FILE_TRANSFER_HEADER,
        "FRAME_TYPE_FILE_CHUNK": FRAME_TYPE_FILE_CHUNK,
        "FRAME_TYPE_FILE_RESUME": FRAME_TYPE_FILE_RESUME,
        "FRAME_TYPE_FILE_HASH": FRAME_TYPE_FILE_HASH,
        "FRAME_TYPE_CAPABILITY_NEGOTIATION": FRAME_TYPE_CAPABILITY_NEGOTIATION,
        "FRAME_TYPE_HEARTBEAT": FRAME_TYPE_HEARTBEAT,
        "FRAME_TYPE_ABR_FEEDBACK": FRAME_TYPE_ABR_FEEDBACK,
        "FRAME_TYPE_HANDOFF_ACK": FRAME_TYPE_HANDOFF_ACK,
        "FRAME_TYPE_PAIRING_PROOF": FRAME_TYPE_PAIRING_PROOF,
        "FRAME_TYPE_PAIRING_ACK": FRAME_TYPE_PAIRING_ACK,
        "FRAME_TYPE_VIDEO_CAPABILITIES": FRAME_TYPE_VIDEO_CAPABILITIES,
        "FRAME_TYPE_VIDEO_SETTINGS": FRAME_TYPE_VIDEO_SETTINGS,
        "VIDEO_CODEC_H264": VIDEO_CODEC_H264,
        "VIDEO_CODEC_H265": VIDEO_CODEC_H265,
        "VIDEO_CAPABILITIES_MAX_CODECS": VIDEO_CAPABILITIES_MAX_CODECS,
        "VIDEO_MAX_DIMENSION": VIDEO_MAX_DIMENSION,
        "VIDEO_MIN_MAX_SIZE": VIDEO_MIN_MAX_SIZE,
        "VIDEO_MAX_FPS": VIDEO_MAX_FPS,
        "HANDOFF_ACK_VERSION": HANDOFF_ACK_VERSION,
        "HANDOFF_ACK_BYTES": HANDOFF_ACK_BYTES,
        "AUDIO_OPUS_SAMPLE_RATE_HZ": AUDIO_OPUS_SAMPLE_RATE_HZ,
        "AUDIO_OPUS_FRAME_DURATION_MS": AUDIO_OPUS_FRAME_DURATION_MS,
        "AUDIO_OPUS_MAX_BYTES": AUDIO_OPUS_MAX_BYTES,
        "AUDIO_MAX_CHANNELS": AUDIO_MAX_CHANNELS,
        "NOTIFICATION_APP_NAME_MAX_BYTES": NOTIFICATION_APP_NAME_MAX_BYTES,
        "NOTIFICATION_TITLE_MAX_BYTES": NOTIFICATION_TITLE_MAX_BYTES,
        "NOTIFICATION_BODY_MAX_BYTES": NOTIFICATION_BODY_MAX_BYTES,
        "NOTIFICATION_ICON_MAX_BYTES": NOTIFICATION_ICON_MAX_BYTES,
        "QUICK_REPLY_TEXT_MAX_BYTES": QUICK_REPLY_TEXT_MAX_BYTES,
        "FILE_CHUNK_DEFAULT_BYTES": FILE_CHUNK_DEFAULT_BYTES,
        "FILE_CHUNK_MAX_BYTES": FILE_CHUNK_MAX_BYTES,
        "FILE_NAME_MAX_BYTES": FILE_NAME_MAX_BYTES,
        "FILE_SHA256_LEN": FILE_SHA256_LEN,
        "FILE_TRANSFER_MAX_BYTES": FILE_TRANSFER_MAX_BYTES,
        "PROTOCOL_VERSION": PROTOCOL_VERSION,
        "MIN_SUPPORTED_PROTOCOL_VERSION": MIN_SUPPORTED_PROTOCOL_VERSION,
        "CAPABILITY_VIDEO": CAPABILITY_VIDEO,
        "CAPABILITY_AUDIO": CAPABILITY_AUDIO,
        "CAPABILITY_CONTROL": CAPABILITY_CONTROL,
        "CAPABILITY_CLIPBOARD": CAPABILITY_CLIPBOARD,
        "CAPABILITY_NOTIFICATIONS": CAPABILITY_NOTIFICATIONS,
        "CAPABILITY_FILE_TRANSFER": CAPABILITY_FILE_TRANSFER,
        "KNOWN_CAPABILITIES": KNOWN_CAPABILITIES,
        "CAPABILITY_DISPLAY_NAME_MAX_BYTES": CAPABILITY_DISPLAY_NAME_MAX_BYTES,
        "ABR_START_KBPS": ABR_START_KBPS,
        "ABR_MIN_BITRATE_KBPS": ABR_MIN_BITRATE_KBPS,
        "ABR_MAX_BITRATE_KBPS": ABR_MAX_BITRATE_KBPS,
        "ABR_MAX_RTT_US": ABR_MAX_RTT_US,
        "ABR_MAX_DECODE_P50_US": ABR_MAX_DECODE_P50_US,
        "INJECTOR_TOKEN_BYTES": INJECTOR_TOKEN_BYTES,
        "QR_PAIRING_URI_VERSION": openmirror_core::discovery::qr_pairing::QR_PAIRING_URI_VERSION,
        "QR_PAIRING_SECRET_BYTES": openmirror_core::discovery::qr_pairing::QR_PAIRING_SECRET_BYTES,
        "QR_PAIRING_PROOF_VERSION": openmirror_core::discovery::qr_pairing::QR_PAIRING_PROOF_VERSION,
        "QR_PAIRING_PROOF_BYTES": openmirror_core::discovery::qr_pairing::QR_PAIRING_PROOF_BYTES,
        "QR_PAIRING_ACK_BYTES": openmirror_core::discovery::qr_pairing::QR_PAIRING_ACK_BYTES,
        "QR_PAIRING_DEFAULT_TTL_MS": openmirror_core::discovery::qr_pairing::QR_PAIRING_DEFAULT_TTL_MS,
        "QR_PAIRING_MAX_TTL_MS": openmirror_core::discovery::qr_pairing::QR_PAIRING_MAX_TTL_MS,
        "QR_PAIRING_MAX_FAILED_ATTEMPTS": openmirror_core::discovery::qr_pairing::QR_PAIRING_MAX_FAILED_ATTEMPTS,
    })
}

fn wire_constants_paths() -> (std::path::PathBuf, std::path::PathBuf) {
    let canonical = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("wire-constants.json");
    let android = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .join("android-server/server-apk/src/test/resources/wire-constants.json");
    (canonical, android)
}

#[test]
#[cfg(feature = "test-utils")]
fn generate_wire_constants() {
    let json = serde_json::to_string_pretty(&canonical_wire_constants()).unwrap() + "\n";
    let (canonical, android) = wire_constants_paths();
    std::fs::write(&canonical, &json).unwrap();
    std::fs::write(&android, &json).unwrap();
    eprintln!(
        "Wrote wire constants to {} and {}",
        canonical.display(),
        android.display()
    );
}

#[test]
fn verify_wire_constants() {
    let (canonical, _) = wire_constants_paths();
    let stored: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&canonical).expect("read wire-constants.json"),
    )
    .expect("parse wire-constants.json");
    assert_eq!(
        stored,
        canonical_wire_constants(),
        "wire-constants.json is stale — regenerate with \
         `cargo test -p openmirror-core --test gen_vectors --features test-utils generate_wire_constants`"
    );
}

#[test]
#[cfg(feature = "test-utils")]
fn generate_vectors() {
    // X25519 clamping: byte[0] &= 248, byte[31] &= 127, byte[31] |= 64
    // Alice: first byte=1 (clamped to 0), last byte=1 (clamped to 65)
    // Bob: first byte=2 (clamped to 0), last byte=2 (clamped to 66)
    // Result: distinct clamped scalars -> different public keys
    let alice_seed = [
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1,
    ];
    let bob_seed = [
        2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 2,
    ];

    let alice = make_deterministic_keypair(&alice_seed);
    let bob = make_deterministic_keypair(&bob_seed);

    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, s2d) = derive_session_keys(&shared).unwrap();

    let combined_fp = compute_combined_fingerprint(&alice.public(), &bob.public());
    let sas_words = fingerprint_to_sas_string(&combined_fp);
    let android_sas_hex = hex::encode(&combined_fp.as_bytes()[..6]);

    let plaintext = b"Hello OpenMirror! Test vector for cross-platform verification.";
    let aad = b"openmirror-test-aad";
    let seq: u64 = 1;
    let stream_id: u32 = 0;
    let nonce = Nonce::from_seq_and_stream(seq, stream_id);
    let ciphertext = encrypt(&d2s, &nonce, aad, plaintext).unwrap();

    let video_frame_wire = canonical_video_wire();
    let (control_wire, control_plaintext) = canonical_control_wire(&d2s);
    let (session_info_wire, session_info_plaintext) = canonical_session_info_wire(&d2s);
    let phase2 = canonical_phase2_vectors();
    let qr_offer = QrPairingOffer::new(
        alice.public(),
        "192.168.1.20",
        7200,
        [0x22; QR_PAIRING_SECRET_BYTES],
        1_700_000_000_000,
    )
    .unwrap();
    let qr_pairing_uri = qr_offer.encode_uri();
    let qr_pairing_proof = qr_offer.proof_for(&bob.public());

    let vector = CryptoVector {
        alice_private_hex: hex::encode(alice_seed),
        alice_public_base64: base64::engine::general_purpose::STANDARD
            .encode(alice.public().as_bytes()),
        bob_private_hex: hex::encode(bob_seed),
        bob_public_base64: base64::engine::general_purpose::STANDARD
            .encode(bob.public().as_bytes()),
        shared_secret_base64: base64::engine::general_purpose::STANDARD.encode(shared.as_bytes()),
        d2s_key_base64: base64::engine::general_purpose::STANDARD.encode(d2s.as_bytes()),
        s2d_key_base64: base64::engine::general_purpose::STANDARD.encode(s2d.as_bytes()),
        combined_fingerprint_hex: hex::encode(combined_fp.as_bytes()),
        sas_words,
        android_sas_hex,
        aead_encrypt: AeadVector {
            plaintext_base64: base64::engine::general_purpose::STANDARD.encode(plaintext),
            aad_base64: base64::engine::general_purpose::STANDARD.encode(aad),
            nonce_hex: hex::encode(nonce.as_bytes()),
            ciphertext_data_base64: base64::engine::general_purpose::STANDARD
                .encode(&ciphertext.data),
            ciphertext_tag_hex: hex::encode(ciphertext.tag),
        },
        video_frame_wire_hex: hex::encode(&video_frame_wire),
        control_frame_wire_hex: hex::encode(&control_wire),
        control_plaintext_base64: base64::engine::general_purpose::STANDARD
            .encode(&control_plaintext),
        session_info_frame_wire_hex: hex::encode(&session_info_wire),
        session_info_plaintext_base64: base64::engine::general_purpose::STANDARD
            .encode(&session_info_plaintext),
        clipboard_plaintext_base64: base64::engine::general_purpose::STANDARD
            .encode(&phase2.clipboard),
        multi_touch_plaintext_base64: base64::engine::general_purpose::STANDARD
            .encode(&phase2.multi_touch),
        audio_opus_frame_hex: hex::encode(&phase2.audio_opus_frame_hex),
        notification_frame_hex: hex::encode(&phase2.notification_frame_hex),
        quick_reply_hex: hex::encode(&phase2.quick_reply_hex),
        file_transfer_header_hex: hex::encode(&phase2.file_transfer_header_hex),
        file_chunk_hex: hex::encode(&phase2.file_chunk_hex),
        file_resume_hex: hex::encode(&phase2.file_resume_hex),
        file_hash_hex: hex::encode(&phase2.file_hash_hex),
        capability_negotiation_hex: hex::encode(&phase2.capability_negotiation_hex),
        heartbeat_hex: hex::encode(&phase2.heartbeat_hex),
        abr_feedback_hex: hex::encode(&phase2.abr_feedback_hex),
        video_capabilities_hex: hex::encode(&phase2.video_capabilities_hex),
        video_settings_hex: hex::encode(&phase2.video_settings_hex),
        qr_pairing_uri,
        qr_pairing_proof_hex: hex::encode(qr_pairing_proof.encode()),
        qr_pairing_ack_hex: hex::encode(pairing_ack_payload()),
    };

    let json = serde_json::to_string_pretty(&vector).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("crypto-vectors.json");
    std::fs::write(&path, &json).unwrap();
    eprintln!("Wrote vectors to {}", path.display());
}

#[test]
fn verify_vectors() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("crypto-vectors.json");
    let json = std::fs::read_to_string(&path).unwrap();
    let vector: CryptoVector = serde_json::from_str(&json).unwrap();

    let mut alice_seed = [0u8; 32];
    hex::decode_to_slice(&vector.alice_private_hex, &mut alice_seed).unwrap();
    let mut bob_seed = [0u8; 32];
    hex::decode_to_slice(&vector.bob_private_hex, &mut bob_seed).unwrap();
    let alice = make_deterministic_keypair(&alice_seed);
    let bob = make_deterministic_keypair(&bob_seed);

    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(alice.public().as_bytes()),
        vector.alice_public_base64,
        "alice public key mismatch"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(bob.public().as_bytes()),
        vector.bob_public_base64,
        "bob public key mismatch"
    );

    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(shared.as_bytes()),
        vector.shared_secret_base64,
        "shared secret mismatch"
    );

    let (d2s, s2d) = derive_session_keys(&shared).unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(d2s.as_bytes()),
        vector.d2s_key_base64,
        "d2s key mismatch"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(s2d.as_bytes()),
        vector.s2d_key_base64,
        "s2d key mismatch"
    );

    let combined_fp = compute_combined_fingerprint(&alice.public(), &bob.public());
    assert_eq!(
        hex::encode(combined_fp.as_bytes()),
        vector.combined_fingerprint_hex,
        "fingerprint mismatch"
    );

    let sas = fingerprint_to_sas_string(&combined_fp);
    assert_eq!(sas, vector.sas_words, "SAS words mismatch");
    let android_sas = hex::encode(&combined_fp.as_bytes()[..6]);
    assert_eq!(
        android_sas, vector.android_sas_hex,
        "Android SAS hex mismatch"
    );

    let plaintext = base64::engine::general_purpose::STANDARD
        .decode(&vector.aead_encrypt.plaintext_base64)
        .unwrap();
    let aad = base64::engine::general_purpose::STANDARD
        .decode(&vector.aead_encrypt.aad_base64)
        .unwrap();
    let mut nonce_bytes = [0u8; 12];
    hex::decode_to_slice(&vector.aead_encrypt.nonce_hex, &mut nonce_bytes).unwrap();
    let nonce = Nonce(nonce_bytes);

    let expected_ct_data = base64::engine::general_purpose::STANDARD
        .decode(&vector.aead_encrypt.ciphertext_data_base64)
        .unwrap();
    let mut expected_ct_tag = [0u8; TAG_LEN];
    hex::decode_to_slice(
        &vector.aead_encrypt.ciphertext_tag_hex,
        &mut expected_ct_tag,
    )
    .unwrap();

    let ciphertext = encrypt(&d2s, &nonce, &aad, &plaintext).unwrap();
    assert_eq!(
        ciphertext.data, expected_ct_data,
        "ciphertext data mismatch"
    );
    assert_eq!(ciphertext.tag, expected_ct_tag, "ciphertext tag mismatch");

    // G0 wire vectors: byte-exact rebuild + Rust-side decode of the video vector.
    let video_wire = hex::decode(&vector.video_frame_wire_hex).expect("video wire hex");
    assert_eq!(
        video_wire,
        canonical_video_wire(),
        "video frame wire vector mismatch"
    );
    let mut decoder = FrameDecoder::new();
    decoder.feed(&video_wire);
    let frame = decoder
        .try_decode()
        .expect("video vector decode error")
        .expect("video vector must decode via FrameDecoder");
    assert_eq!(
        frame.frame_type,
        FrameType::VideoFrame,
        "frame type mismatch"
    );
    match frame.payload {
        FramePayload::Video(v) => {
            assert_eq!(v.seq, 1, "video seq mismatch");
            assert_eq!(v.width, 1920, "video width mismatch");
            assert_eq!(v.data.data, vec![0xAA, 0xBB, 0xCC], "video data mismatch");
        }
        other => panic!("expected video payload, got {other:?}"),
    }

    let (control_wire, control_plaintext) = canonical_control_wire(&d2s);
    assert_eq!(
        hex::decode(&vector.control_frame_wire_hex).expect("control wire hex"),
        control_wire,
        "control frame wire vector mismatch"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&vector.control_plaintext_base64)
            .expect("control plaintext b64"),
        control_plaintext,
        "control plaintext mismatch"
    );

    // G1 session-info vector: byte-exact rebuild + envelope assertions.
    let (session_wire, session_plaintext) = canonical_session_info_wire(&d2s);
    let stored_session_wire =
        hex::decode(&vector.session_info_frame_wire_hex).expect("session-info wire hex");
    assert_eq!(
        stored_session_wire, session_wire,
        "session-info frame wire vector mismatch"
    );
    assert_eq!(
        u32::from_le_bytes(stored_session_wire[4..8].try_into().unwrap()),
        SESSION_INFO_FRAME_TYPE,
        "session-info frame type must be 0x05"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&vector.session_info_plaintext_base64)
            .expect("session-info plaintext b64"),
        session_plaintext,
        "session-info plaintext mismatch"
    );

    // Phase 2a golden vectors: byte-exact rebuild from real writers + strict
    // bounded decode round-trips.
    let phase2 = canonical_phase2_vectors();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&vector.clipboard_plaintext_base64)
            .expect("clipboard b64"),
        phase2.clipboard,
        "clipboard vector mismatch"
    );
    assert_eq!(
        openmirror_core::protocol::control::parse_clipboard_event(&phase2.clipboard).unwrap(),
        "OpenMirror — héllo 🚀"
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&vector.multi_touch_plaintext_base64)
            .expect("multi-touch b64"),
        phase2.multi_touch,
        "multi-touch vector mismatch"
    );
    assert_eq!(
        parse_multi_touch_event(&phase2.multi_touch).unwrap(),
        canonical_multi_touch_event()
    );

    macro_rules! check_phase2 {
        ($field:ident, $ty:ty, $expected:expr) => {{
            let stored = hex::decode(&vector.$field).expect(concat!(stringify!($field), " hex"));
            assert_eq!(
                stored, phase2.$field,
                concat!(stringify!($field), " mismatch")
            );
            assert_eq!(<$ty>::decode(&stored).unwrap(), $expected);
            assert_eq!($expected.encode().unwrap(), stored);
        }};
    }
    check_phase2!(audio_opus_frame_hex, AudioFrame, canonical_audio_frame());
    check_phase2!(
        notification_frame_hex,
        NotificationMessage,
        canonical_notification()
    );
    check_phase2!(
        quick_reply_hex,
        QuickReplyFrame,
        QuickReplyFrame {
            notification_id: 42,
            text: "On my way".into()
        }
    );
    check_phase2!(
        file_transfer_header_hex,
        FileTransferHeader,
        canonical_file_header()
    );
    check_phase2!(
        file_chunk_hex,
        FileChunk,
        FileChunk {
            transfer_id: 9,
            offset: 0,
            data: vec![0xDE, 0xAD, 0xBE, 0xEF]
        }
    );
    check_phase2!(
        file_resume_hex,
        FileResume,
        FileResume {
            transfer_id: 9,
            next_offset: 65_536
        }
    );
    check_phase2!(
        file_hash_hex,
        FileHashHeader,
        FileHashHeader {
            transfer_id: 9,
            offset: 1_048_576,
            sha256: [0xCD; FILE_SHA256_LEN]
        }
    );
    check_phase2!(
        capability_negotiation_hex,
        CapabilityNegotiation,
        CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: CAPABILITY_VIDEO
                | CAPABILITY_AUDIO
                | CAPABILITY_CONTROL
                | CAPABILITY_CLIPBOARD
                | CAPABILITY_NOTIFICATIONS
                | CAPABILITY_FILE_TRANSFER,
            display_name: "Workstation".into()
        }
    );
    check_phase2!(
        heartbeat_hex,
        Heartbeat,
        Heartbeat {
            seq: 11,
            timestamp_us: 123_456_789,
            reply_to: Some(10)
        }
    );
    check_phase2!(
        abr_feedback_hex,
        AbrFeedback,
        AbrFeedback {
            seq: 12,
            rtt_us: 15_000,
            decode_p50_us: 8_000,
            target_bitrate_kbps: 12_000
        }
    );
    check_phase2!(
        video_capabilities_hex,
        VideoCapabilities,
        VideoCapabilities {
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
        }
    );
    check_phase2!(
        video_settings_hex,
        VideoSettings,
        VideoSettings {
            codec: VIDEO_CODEC_H265,
            max_size: 1920,
            max_fps: 60,
            bitrate_kbps: 12_000,
        }
    );

    // QR LAN pairing: URI round-trip + HMAC proof vector + ack payload.
    let qr_offer = QrPairingOffer::parse_uri(&vector.qr_pairing_uri).unwrap();
    assert_eq!(
        qr_offer.desktop_public(),
        alice.public(),
        "QR desktop public key mismatch"
    );
    assert_eq!(qr_offer.host(), "192.168.1.20");
    assert_eq!(qr_offer.port(), 7200);
    assert_eq!(qr_offer.secret(), &[0x22; QR_PAIRING_SECRET_BYTES]);
    assert_eq!(qr_offer.expires_at_ms(), 1_700_000_000_000);
    assert_eq!(qr_offer.encode_uri(), vector.qr_pairing_uri);
    let proof = qr_offer.proof_for(&bob.public());
    assert_eq!(hex::encode(proof.encode()), vector.qr_pairing_proof_hex);
    assert_eq!(
        QrPairingProof::decode(&hex::decode(&vector.qr_pairing_proof_hex).unwrap()).unwrap(),
        proof
    );
    assert_eq!(
        hex::encode(pairing_ack_payload()),
        vector.qr_pairing_ack_hex
    );
}
