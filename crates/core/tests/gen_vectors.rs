use std::path::Path;

use base64::Engine;
use openmirror_core::crypto::aead::{encrypt, Ciphertext, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::compute_combined_fingerprint;
use openmirror_core::crypto::kdf::{derive_session_keys, EncryptionKey};
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::crypto::sas::fingerprint_to_sas_string;
use openmirror_core::protocol::control::{ClipboardEvent, ControlEvent, TouchAction, TouchEvent};
use openmirror_core::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::FrameDecoder;
use openmirror_core::transport::common::{
    build_control_frame, build_session_info_frame, CONTROL_AAD, CONTROL_STREAM_ID,
    SESSION_INFO_FRAME_TYPE,
};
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
    /// C3 (Direction B): bincode plaintext of one canonical
    /// `ControlEvent::Clipboard` — `[4B LE variant=5][8B LE UTF-8 len][bytes]`.
    /// The sample is deliberately non-ASCII + astral so the length field's
    /// byte-vs-char semantics stay pinned on every platform.
    clipboard_plaintext_base64: String,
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

/// Canonical C3 clipboard sample — non-ASCII + astral so both APKs prove they
/// bound the length field in UTF-8 bytes, not chars.
const CLIPBOARD_SAMPLE: &str = "héllo wörld ✓ 1234 🚀";

/// Canonical desktop→device `ControlEvent::Clipboard` plaintext (C3):
/// `[4B LE variant=5][8B LE UTF-8 byte length][bytes]`.
fn canonical_clipboard_plaintext() -> Vec<u8> {
    let event = ControlEvent::Clipboard(ClipboardEvent {
        text: CLIPBOARD_SAMPLE.to_string(),
    });
    bincode::serialize(&event).expect("serialize clipboard event")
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
            .encode(canonical_clipboard_plaintext()),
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

    // C3 clipboard vector: byte-exact rebuild, variant-5 tag pinned, and a
    // round trip through the real deserializer.
    let clipboard_plaintext = canonical_clipboard_plaintext();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&vector.clipboard_plaintext_base64)
            .expect("clipboard plaintext b64"),
        clipboard_plaintext,
        "clipboard plaintext mismatch"
    );
    assert_eq!(
        u32::from_le_bytes(clipboard_plaintext[0..4].try_into().unwrap()),
        5,
        "clipboard must be ControlEvent variant 5"
    );
    let decoded: ControlEvent =
        bincode::deserialize(&clipboard_plaintext).expect("clipboard bincode decode");
    assert_eq!(
        decoded,
        ControlEvent::Clipboard(ClipboardEvent {
            text: CLIPBOARD_SAMPLE.to_string(),
        }),
        "clipboard vector must decode to the canonical sample"
    );
}
