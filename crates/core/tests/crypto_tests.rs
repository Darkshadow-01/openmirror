use openmirror_core::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::{
    compute_combined_fingerprint, compute_fingerprint, fingerprint_to_sas_string, Fingerprint,
    FINGERPRINT_LEN,
};
use openmirror_core::crypto::kdf::{derive_session_keys, ENC_KEY_LEN};
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::{KeyPair, PublicKey, PRIVATE_KEY_LEN, PUBLIC_KEY_LEN};
use openmirror_core::crypto::replay_protection::ReplayProtection;
use openmirror_core::protocol::control::{
    ControlEvent, KeyAction, KeyEvent, ScrollEvent, TouchAction, TouchEvent,
};
use openmirror_core::protocol::frame::{
    Codec, Frame, FramePayload, FrameType, Heartbeat, VideoFrame,
};
use openmirror_core::protocol::frame_codec::{decode_frame, encode_frame};
use openmirror_core::protocol::handshake::{capabilities, HandshakePayload};

#[test]
fn test_keypair_generation() {
    let kp = KeyPair::generate();
    assert_eq!(kp.public().as_bytes().len(), PUBLIC_KEY_LEN);
    assert_eq!(kp.private().as_bytes().len(), PRIVATE_KEY_LEN);
}

#[test]
fn test_keypair_deterministic_from_bytes() {
    let mut private_bytes = [0u8; PRIVATE_KEY_LEN];
    private_bytes[0] = 1;
    let pk = PublicKey::from_bytes([2u8; PUBLIC_KEY_LEN]);
    let kp = openmirror_core::crypto::keypair::KeyPair {
        private: openmirror_core::crypto::keypair::PrivateKey::from_bytes(private_bytes),
        public: pk,
    };
    assert_eq!(kp.public().as_bytes(), &[2u8; PUBLIC_KEY_LEN]);
    assert_eq!(kp.private().as_bytes()[0], 1);
}

#[test]
fn test_public_key_from_slice() {
    let bytes = [42u8; PUBLIC_KEY_LEN];
    let pk = PublicKey::from_slice(&bytes).unwrap();
    assert_eq!(pk.as_bytes(), &bytes);
}

#[test]
fn test_public_key_from_slice_wrong_length() {
    let bytes = [42u8; 16];
    assert!(PublicKey::from_slice(&bytes).is_err());
}

#[test]
fn test_public_key_base64_round_trip() {
    let kp = KeyPair::generate();
    let b64 = kp.public().to_base64();
    let parsed = PublicKey::from_base64(&b64).unwrap();
    assert_eq!(kp.public(), parsed);
}

#[test]
fn test_shared_secret_computation() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let secret_alice = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let secret_bob = compute_shared_secret(bob.private(), &alice.public()).unwrap();
    assert_eq!(secret_alice.as_bytes(), secret_bob.as_bytes());
}

#[test]
fn test_shared_secret_deterministic() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let s1 = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let s2 = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    assert_eq!(s1.as_bytes(), s2.as_bytes());
}

#[test]
fn test_session_key_derivation() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, s2d) = derive_session_keys(&shared).unwrap();
    assert_eq!(d2s.as_bytes().len(), ENC_KEY_LEN);
    assert_eq!(s2d.as_bytes().len(), ENC_KEY_LEN);
    assert_ne!(d2s.as_bytes(), s2d.as_bytes());
}

#[test]
fn test_session_key_derivation_deterministic() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s1, _) = derive_session_keys(&shared).unwrap();
    let (d2s2, _) = derive_session_keys(&shared).unwrap();
    assert_eq!(d2s1.as_bytes(), d2s2.as_bytes());
}

#[test]
fn test_encrypt_decrypt_round_trip() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let plaintext = b"Hello, OpenMirror!";
    let aad = b"frame_data";
    let nonce = Nonce::from_seq_and_stream(1, 0);
    let ciphertext = encrypt(&d2s, &nonce, aad, plaintext).unwrap();
    let decrypted = decrypt(&d2s, &nonce, aad, &ciphertext).unwrap();
    assert_eq!(plaintext.as_slice(), decrypted.as_slice());
}

#[test]
fn test_encrypt_with_seq_round_trip() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let plaintext = b"Test frame payload";
    let aad = b"video_frame_42";
    let nonce = Nonce::from_seq_and_stream(42, 0);
    let ciphertext = encrypt(&d2s, &nonce, aad, plaintext).unwrap();
    let decrypted = decrypt(&d2s, &nonce, aad, &ciphertext).unwrap();
    assert_eq!(plaintext.as_slice(), decrypted.as_slice());
}

#[test]
fn test_encrypt_deterministic() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let plaintext = b"Deterministic test";
    let aad = b"aad";
    let nonce = Nonce::from_seq_and_stream(100, 1);
    let c1 = encrypt(&d2s, &nonce, aad, plaintext).unwrap();
    let c2 = encrypt(&d2s, &nonce, aad, plaintext).unwrap();
    assert_eq!(c1.data, c2.data);
    assert_eq!(c1.tag, c2.tag);
}

#[test]
fn test_wrong_key_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let eve = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let shared_eve = compute_shared_secret(alice.private(), &eve.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let (d2s_eve, _) = derive_session_keys(&shared_eve).unwrap();
    let plaintext = b"Secret message";
    let aad = b"aad";
    let nonce = Nonce::from_seq_and_stream(1, 0);
    let ciphertext = encrypt(&d2s, &nonce, aad, plaintext).unwrap();
    assert!(decrypt(&d2s_eve, &nonce, aad, &ciphertext).is_err());
}

#[test]
fn test_wrong_aad_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let plaintext = b"Test";
    let nonce = Nonce::from_seq_and_stream(1, 0);
    let ciphertext = encrypt(&d2s, &nonce, b"correct_aad", plaintext).unwrap();
    assert!(decrypt(&d2s, &nonce, b"wrong_aad", &ciphertext).is_err());
}

#[test]
fn test_wrong_nonce_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let plaintext = b"Test";
    let aad = b"aad";
    let ciphertext = encrypt(&d2s, &Nonce::from_seq_and_stream(1, 0), aad, plaintext).unwrap();
    assert!(decrypt(&d2s, &Nonce::from_seq_and_stream(2, 0), aad, &ciphertext).is_err());
}

#[test]
fn test_ciphertext_serialization() {
    let ct = Ciphertext::new(vec![1, 2, 3, 4, 5], [0xAA; TAG_LEN]);
    let serialized = bincode::serialize(&ct).unwrap();
    let deserialized: Ciphertext = bincode::deserialize(&serialized).unwrap();
    assert_eq!(ct, deserialized);
}

#[test]
fn test_fingerprint_computation() {
    let kp = KeyPair::generate();
    let fp = compute_fingerprint(&kp.public());
    assert_eq!(fp.as_bytes().len(), FINGERPRINT_LEN);
}

#[test]
fn test_fingerprint_deterministic() {
    let kp = KeyPair::generate();
    let fp1 = compute_fingerprint(&kp.public());
    let fp2 = compute_fingerprint(&kp.public());
    assert_eq!(fp1, fp2);
}

#[test]
fn test_fingerprint_hex_round_trip() {
    let kp = KeyPair::generate();
    let fp = compute_fingerprint(&kp.public());
    let hex_str = fp.to_hex();
    let parsed = Fingerprint::from_hex(&hex_str).unwrap();
    assert_eq!(fp, parsed);
}

#[test]
fn test_combined_fingerprint_deterministic() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp1 = compute_combined_fingerprint(&alice.public(), &bob.public());
    let fp2 = compute_combined_fingerprint(&alice.public(), &bob.public());
    assert_eq!(fp1, fp2);
}

#[test]
fn test_combined_fingerprint_symmetry() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp_ab = compute_combined_fingerprint(&alice.public(), &bob.public());
    let fp_ba = compute_combined_fingerprint(&bob.public(), &alice.public());
    assert_eq!(fp_ab, fp_ba);
}

#[test]
fn test_sas_string_generation() {
    let kp = KeyPair::generate();
    let fp = compute_fingerprint(&kp.public());
    let sas = fingerprint_to_sas_string(&fp);
    assert_eq!(sas.len(), 12); // 6 bytes → 12 hex chars
    assert!(sas.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn test_replay_protection_basic() {
    let mut rp = ReplayProtection::new();
    assert!(rp.check_and_advance(1).is_ok());
    assert!(rp.check_and_advance(2).is_ok());
    assert!(rp.check_and_advance(3).is_ok());
    assert_eq!(rp.max_seq(), 3);
}

#[test]
fn test_replay_protection_rejects_old() {
    let mut rp = ReplayProtection::new();
    rp.check_and_advance(5).unwrap();
    assert!(rp.check_and_advance(4).is_err());
    assert!(rp.check_and_advance(3).is_err());
    assert!(rp.check_and_advance(5).is_err());
}

#[test]
fn test_replay_protection_reset() {
    let mut rp = ReplayProtection::new();
    rp.check_and_advance(10).unwrap();
    rp.reset();
    assert_eq!(rp.max_seq(), 0);
    assert!(rp.check_and_advance(1).is_ok());
}

#[test]
fn test_frame_serialization_round_trip() {
    let frame = Frame {
        frame_type: FrameType::Heartbeat,
        seq: 42,
        timestamp_us: 12345678,
        stream_id: 2,
        payload: FramePayload::Heartbeat(Heartbeat {
            seq: 42,
            timestamp_us: 12345678,
            remb_bps: Some(1_000_000),
            fraction_lost: 10,
            cumulative_lost: 5,
            highest_seq: 100,
        }),
    };
    let serialized = bincode::serialize(&frame).unwrap();
    let deserialized: Frame = bincode::deserialize(&serialized).unwrap();
    assert_eq!(frame, deserialized);
}

#[test]
fn test_frame_codec_round_trip() {
    let frame = Frame {
        frame_type: FrameType::VideoFrame,
        seq: 42,
        timestamp_us: 987654321,
        stream_id: 0,
        payload: FramePayload::Video(VideoFrame {
            seq: 42,
            timestamp_us: 987654321,
            codec: Codec::H264,
            is_keyframe: true,
            width: 1920,
            height: 1080,
            data: Ciphertext::new(vec![0u8; 100], [0u8; 16]),
        }),
    };
    let encoded = encode_frame(&frame).unwrap();
    let decoded = decode_frame(&encoded).unwrap();
    assert_eq!(frame, decoded);
}

#[test]
fn test_handshake_serialization() {
    let payload = HandshakePayload {
        version: 1,
        public_key: vec![1u8; 32],
        capabilities: capabilities::VIDEO | capabilities::CONTROL,
        device_info: "OpenMirror Desktop 1.0".to_string(),
        session_id: String::new(),
    };
    let serialized = bincode::serialize(&payload).unwrap();
    let deserialized: HandshakePayload = bincode::deserialize(&serialized).unwrap();
    assert_eq!(payload.version, deserialized.version);
    assert_eq!(payload.capabilities, deserialized.capabilities);
}

#[test]
fn test_touch_event_serialization() {
    let event = TouchEvent {
        pointer_id: 0,
        action: TouchAction::Down,
        x: 100.0,
        y: 200.0,
        pressure: 0.5,
        timestamp_us: 12345,
    };
    let control = ControlEvent::Touch(event);
    let bytes = bincode::serialize(&control).unwrap();
    let parsed = ControlEvent::from_bytes(&bytes).unwrap();
    assert_eq!(control, parsed);
}

#[test]
fn test_key_event_serialization() {
    let event = KeyEvent {
        keycode: 65,
        action: KeyAction::Down,
        character: Some('A'),
        modifiers: 1,
        timestamp_us: 12345,
    };
    let control = ControlEvent::Key(event);
    let bytes = bincode::serialize(&control).unwrap();
    let parsed = ControlEvent::from_bytes(&bytes).unwrap();
    assert_eq!(control, parsed);
}

#[test]
fn test_scroll_event_serialization() {
    let event = ScrollEvent {
        hscroll: 0.0,
        vscroll: -3.0,
        timestamp_us: 12345,
    };
    let control = ControlEvent::Scroll(event);
    let bytes = bincode::serialize(&control).unwrap();
    let parsed = ControlEvent::from_bytes(&bytes).unwrap();
    assert_eq!(control, parsed);
}

use proptest::prelude::*;

proptest! {
    #[test]
    fn test_encrypt_decrypt_property(
        plaintext in prop::collection::vec(any::<u8>(), 0..10000),
        seq in any::<u64>(),
        stream_id in any::<u32>(),
    ) {
        let alice = KeyPair::generate();
        let bob = KeyPair::generate();
        let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
        let (d2s, _) = derive_session_keys(&shared).unwrap();
        let nonce = Nonce::from_seq_and_stream(seq, stream_id);
        let ciphertext = encrypt(&d2s, &nonce, b"test_aad", &plaintext).unwrap();
        let decrypted = decrypt(&d2s, &nonce, b"test_aad", &ciphertext).unwrap();
        prop_assert_eq!(plaintext, decrypted);
    }

    #[test]
    fn test_fingerprint_stability(seed in any::<[u8; 32]>()) {
        let pk = PublicKey::from_bytes(seed);
        let fp1 = compute_fingerprint(&pk);
        let fp2 = compute_fingerprint(&pk);
        prop_assert_eq!(fp1, fp2);
    }

    #[test]
    fn test_replay_protection_monotonic(seqs in prop::collection::vec(any::<u64>(), 0..100)) {
        let mut rp = ReplayProtection::new();
        for seq in seqs { let _ = rp.check_and_advance(seq); }
        let max = rp.max_seq();
        if max > 0 {
            prop_assert!(rp.check_and_advance(max - 1).is_err());
        }
    }
}
