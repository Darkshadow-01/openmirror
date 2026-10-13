use openmirror_core::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::{
    compute_combined_fingerprint, fingerprint_to_sas_string, Fingerprint, FINGERPRINT_LEN,
};
use openmirror_core::crypto::kdf::{derive_session_keys, ENC_KEY_LEN};
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::{KeyPair, PublicKey, PRIVATE_KEY_LEN, PUBLIC_KEY_LEN};
use openmirror_core::protocol::control::{
    ControlEvent, KeyAction, KeyEvent, ScrollEvent, TouchAction, TouchEvent,
};
use openmirror_core::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::FrameDecoder;

fn encode_frame(frame: &Frame) -> Vec<u8> {
    let payload = bincode::serialize(frame).unwrap();
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(&payload);
    buf
}

fn decode_frame(data: &[u8]) -> Frame {
    let mut d = FrameDecoder::new();
    d.feed(data);
    d.try_decode().unwrap().unwrap()
}

fn compute_fingerprint(pk: &PublicKey) -> Fingerprint {
    let digest = ring::digest::digest(&ring::digest::SHA256, pk.as_bytes());
    let mut fp = [0u8; 32];
    fp.copy_from_slice(digest.as_ref());
    Fingerprint(fp)
}

#[test]
fn test_keypair_generation() {
    let kp = KeyPair::generate();
    assert_eq!(kp.public().as_bytes().len(), PUBLIC_KEY_LEN);
    assert_eq!(kp.private().as_bytes().len(), PRIVATE_KEY_LEN);
}

#[test]
fn test_keypair_deterministic_from_private_bytes() {
    let mut private_bytes = [0u8; PRIVATE_KEY_LEN];
    private_bytes[0] = 1;
    let kp = openmirror_core::crypto::keypair::KeyPair::from_private_bytes(private_bytes);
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
    let word_count = sas.split_whitespace().count();
    assert_eq!(word_count, 6); // 6 words = 48 bits of SAS
}

#[test]
fn test_frame_serialization_round_trip() {
    let frame = Frame {
        frame_type: FrameType::VideoFrame,
        seq: 42,
        timestamp_us: 12345678,
        stream_id: 1,
        payload: FramePayload::Video(VideoFrame {
            seq: 42,
            timestamp_us: 12345678,
            codec: 0,
            is_keyframe: true,
            width: 1920,
            height: 1080,
            data: Ciphertext {
                data: vec![1, 2, 3],
                tag: [0u8; 16],
            },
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
            codec: 0,
            is_keyframe: true,
            width: 1920,
            height: 1080,
            data: Ciphertext::new(vec![0u8; 100], [0u8; 16]),
        }),
    };
    let encoded = encode_frame(&frame);

    // Dump the exact bincode encoding for Android server to match
    // Wire format: [4B LE payload_len][bincode Frame]
    let payload_len = u32::from_le_bytes(encoded[0..4].try_into().unwrap());
    eprintln!("[bincode-dump] total wire len={}", encoded.len());
    eprintln!(
        "[bincode-dump] payload_len field (4B LE): {} (0x{:08x})",
        payload_len, payload_len
    );
    eprintln!(
        "[bincode-dump] Frame bytes ({}B): {:?}",
        payload_len,
        &encoded[4..]
    );

    // Also dump just the Frame payload
    let frame_bytes = &encoded[4..];
    let _offset = 0;
    // FrameType: check what bincode uses
    eprintln!(
        "[bincode-dump] frame_type bytes[0..4]: {:?}",
        &frame_bytes[0..4]
    );
    eprintln!(
        "[bincode-dump] frame_type bytes[0..1]: {:?}",
        &frame_bytes[0..1]
    );

    let decoded = decode_frame(&encoded);
    assert_eq!(frame, decoded);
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
    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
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
    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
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
    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
    assert_eq!(control, parsed);
}

#[test]
fn test_clipboard_event_serialization() {
    use openmirror_core::protocol::control::{ClipboardEvent, CLIPBOARD_TEXT_MAX_BYTES};

    // Non-ASCII + astral chars: the length field must count UTF-8 BYTES.
    let event = ClipboardEvent {
        text: "héllo wörld ✓ 1234 🚀".to_string(),
    };
    let control = ControlEvent::Clipboard(event.clone());
    let bytes = bincode::serialize(&control).unwrap();

    // Pin the bincode layout the Kotlin arms parse:
    // [4B LE variant=5][8B LE UTF-8 byte length][bytes].
    assert_eq!(&bytes[0..4], &5u32.to_le_bytes(), "Clipboard = variant 5");
    let len = u64::from_le_bytes(bytes[4..12].try_into().unwrap());
    assert_eq!(len as usize, event.text.len(), "length field = UTF-8 bytes");
    assert_eq!(
        &bytes[12..],
        event.text.as_bytes(),
        "payload is the raw text"
    );
    assert!(
        event.text.len() <= CLIPBOARD_TEXT_MAX_BYTES,
        "canonical sample must fit the wire cap"
    );

    let parsed: ControlEvent = bincode::deserialize(&bytes).unwrap();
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
        let pk = PublicKey::from_slice(&seed).unwrap();
        let fp1 = compute_fingerprint(&pk);
        let fp2 = compute_fingerprint(&pk);
        prop_assert_eq!(fp1, fp2);
    }

}
