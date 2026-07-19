use std::path::Path;

use base64::Engine;
use openmirror_core::crypto::aead::{encrypt, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::compute_combined_fingerprint;
use openmirror_core::crypto::kdf::derive_session_keys;
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::{KeyPair, PrivateKey, PublicKey};
use openmirror_core::crypto::sas::fingerprint_to_sas_string;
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
}

fn make_deterministic_keypair(seed: &[u8; 32]) -> KeyPair {
    let private = PrivateKey::from_bytes(*seed);
    let public = PublicKey::from_bytes(
        x25519_dalek::PublicKey::from(
            &x25519_dalek::StaticSecret::from(*seed),
        )
        .to_bytes(),
    );
    KeyPair { private, public }
}

#[test]
#[cfg(feature = "test-utils")]
fn generate_vectors() {
    // X25519 clamping: byte[0] &= 248, byte[31] &= 127, byte[31] |= 64
    // Alice: first byte=1 (clamped to 0), last byte=1 (clamped to 65)
    // Bob: first byte=2 (clamped to 0), last byte=2 (clamped to 66)
    // Result: distinct clamped scalars -> different public keys
    let alice_seed = [
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 1,
    ];
    let bob_seed = [
        2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 2,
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

    let vector = CryptoVector {
        alice_private_hex: hex::encode(alice_seed),
        alice_public_base64: alice.public().to_base64(),
        bob_private_hex: hex::encode(bob_seed),
        bob_public_base64: bob.public().to_base64(),
        shared_secret_base64: base64::engine::general_purpose::STANDARD
            .encode(shared.as_bytes()),
        d2s_key_base64: base64::engine::general_purpose::STANDARD.encode(d2s.as_bytes()),
        s2d_key_base64: base64::engine::general_purpose::STANDARD.encode(s2d.as_bytes()),
        combined_fingerprint_hex: combined_fp.to_hex(),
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
        alice.public().to_base64(),
        vector.alice_public_base64,
        "alice public key mismatch"
    );
    assert_eq!(
        bob.public().to_base64(),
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
    assert_eq!(combined_fp.to_hex(), vector.combined_fingerprint_hex, "fingerprint mismatch");

    let sas = fingerprint_to_sas_string(&combined_fp);
    assert_eq!(sas, vector.sas_words, "SAS words mismatch");
    let android_sas = hex::encode(&combined_fp.as_bytes()[..6]);
    assert_eq!(android_sas, vector.android_sas_hex, "Android SAS hex mismatch");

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
    hex::decode_to_slice(&vector.aead_encrypt.ciphertext_tag_hex, &mut expected_ct_tag)
        .unwrap();

    let ciphertext = encrypt(&d2s, &nonce, &aad, &plaintext).unwrap();
    assert_eq!(ciphertext.data, expected_ct_data, "ciphertext data mismatch");
    assert_eq!(ciphertext.tag, expected_ct_tag, "ciphertext tag mismatch");
}
