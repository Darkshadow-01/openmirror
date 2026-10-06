// Security tests: crypto correctness, key handling, replay protection, TOFU trust.
// These tests verify security properties, not just functionality.

use openmirror_core::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce, TAG_LEN};
use openmirror_core::crypto::fingerprint::{
    compute_combined_fingerprint, fingerprint_to_sas_string, Fingerprint, FINGERPRINT_LEN,
};
use openmirror_core::crypto::kdf::{derive_session_keys, derive_session_keys_epoch, ENC_KEY_LEN};
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::KeyPair;
use openmirror_core::crypto::trusted_peers::TrustedPeers;
use openmirror_core::protocol::replay_guard::ReplayGuard;
use std::path::Path;

// ── Key Exchange Security ──────────────────────────────────────────────────

#[test]
fn x25519_shared_secret_is_symmetric() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let secret_a = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let secret_b = compute_shared_secret(bob.private(), &alice.public()).unwrap();
    assert_eq!(secret_a.as_bytes(), secret_b.as_bytes());
}

#[test]
fn different_keypairs_produce_different_secrets() {
    let alice1 = KeyPair::generate();
    let alice2 = KeyPair::generate();
    let bob = KeyPair::generate();
    let s1 = compute_shared_secret(alice1.private(), &bob.public()).unwrap();
    let s2 = compute_shared_secret(alice2.private(), &bob.public()).unwrap();
    assert_ne!(s1.as_bytes(), s2.as_bytes());
}

#[test]
fn session_keys_are_deterministic() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s1, s2d1) = derive_session_keys(&shared).unwrap();
    let (d2s2, s2d2) = derive_session_keys(&shared).unwrap();
    assert_eq!(d2s1.as_bytes(), d2s2.as_bytes());
    assert_eq!(s2d1.as_bytes(), s2d2.as_bytes());
}

#[test]
fn d2s_and_s2d_keys_are_different() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, s2d) = derive_session_keys(&shared).unwrap();
    assert_ne!(d2s.as_bytes(), s2d.as_bytes());
}

#[test]
fn different_epochs_produce_different_keys() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s_0, _) = derive_session_keys_epoch(&shared, 0).unwrap();
    let (d2s_1, _) = derive_session_keys_epoch(&shared, 1).unwrap();
    assert_ne!(d2s_0.as_bytes(), d2s_1.as_bytes());
}

#[test]
fn key_rotation_preserves_determinism() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    // Both sides derive epoch 5 independently — must match
    let (d2s_a, s2d_a) = derive_session_keys_epoch(&shared, 5).unwrap();
    let (d2s_b, s2d_b) = derive_session_keys_epoch(&shared, 5).unwrap();
    assert_eq!(d2s_a.as_bytes(), d2s_b.as_bytes());
    assert_eq!(s2d_a.as_bytes(), s2d_b.as_bytes());
}

// ── AEAD Encryption Security ───────────────────────────────────────────────

#[test]
fn encrypt_decrypt_roundtrip() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (key, _) = derive_session_keys(&shared).unwrap();

    let plaintext = b"hello world";
    let nonce = Nonce::from_seq_and_stream(1, 1);
    let aad = b"test-aad";

    let ct = encrypt(&key, &nonce, aad, plaintext).unwrap();
    let pt = decrypt(&key, &nonce, aad, &ct).unwrap();
    assert_eq!(pt, plaintext);
}

#[test]
fn wrong_key_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let eve = KeyPair::generate();
    let shared_ab = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let shared_ae = compute_shared_secret(alice.private(), &eve.public()).unwrap();
    let (key_ab, _) = derive_session_keys(&shared_ab).unwrap();
    let (_, key_ae_s2d) = derive_session_keys(&shared_ae).unwrap();

    let plaintext = b"secret";
    let nonce = Nonce::from_seq_and_stream(1, 1);
    let ct = encrypt(&key_ab, &nonce, b"aad", plaintext).unwrap();

    // Eve cannot decrypt with her key
    let result = decrypt(&key_ae_s2d, &nonce, b"aad", &ct);
    assert!(result.is_err());
}

#[test]
fn wrong_aad_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (key, _) = derive_session_keys(&shared).unwrap();

    let plaintext = b"secret";
    let nonce = Nonce::from_seq_and_stream(1, 1);
    let ct = encrypt(&key, &nonce, b"correct-aad", plaintext).unwrap();

    let result = decrypt(&key, &nonce, b"wrong-aad", &ct);
    assert!(result.is_err());
}

#[test]
fn wrong_nonce_fails_decryption() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (key, _) = derive_session_keys(&shared).unwrap();

    let plaintext = b"secret";
    let nonce1 = Nonce::from_seq_and_stream(1, 1);
    let nonce2 = Nonce::from_seq_and_stream(2, 1);
    let ct = encrypt(&key, &nonce1, b"aad", plaintext).unwrap();

    let result = decrypt(&key, &nonce2, b"aad", &ct);
    assert!(result.is_err());
}

#[test]
fn ciphertext_is_not_plaintext() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (key, _) = derive_session_keys(&shared).unwrap();

    let plaintext = b"hello world";
    let nonce = Nonce::from_seq_and_stream(1, 1);
    let ct = encrypt(&key, &nonce, b"aad", plaintext).unwrap();

    // Ciphertext (data + tag) should not equal plaintext
    assert_ne!(ct.data, plaintext);
    // Tag should be non-zero
    assert_ne!(ct.tag, [0u8; TAG_LEN]);
}

#[test]
fn same_plaintext_produces_different_ciphertexts() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (key, _) = derive_session_keys(&shared).unwrap();

    let plaintext = b"same message";
    let nonce1 = Nonce::from_seq_and_stream(1, 1);
    let nonce2 = Nonce::from_seq_and_stream(2, 1);
    let ct1 = encrypt(&key, &nonce1, b"aad", plaintext).unwrap();
    let ct2 = encrypt(&key, &nonce2, b"aad", plaintext).unwrap();

    // Different nonces → different ciphertexts (semantic security)
    assert_ne!(ct1.data, ct2.data);
}

// ── Replay Protection ──────────────────────────────────────────────────────

#[test]
fn replay_guard_rejects_duplicate_seq() {
    let mut guard = ReplayGuard::new();
    assert!(guard.check(1, 1, 0));
    assert!(!guard.check(1, 1, 0)); // replay
}

#[test]
fn replay_guard_rejects_out_of_order() {
    let mut guard = ReplayGuard::new();
    assert!(guard.check(2, 1, 0));
    assert!(!guard.check(1, 1, 0)); // older seq
}

#[test]
fn replay_guard_accepts_incrementing_seq() {
    let mut guard = ReplayGuard::new();
    for seq in 1..=100 {
        assert!(guard.check(seq, 1, 0));
    }
}

#[test]
fn replay_guard_independent_per_stream() {
    let mut guard = ReplayGuard::new();
    assert!(guard.check(1, 1, 0)); // stream 1
    assert!(guard.check(1, 2, 0)); // stream 2 — different stream, same seq
}

#[test]
fn replay_guard_independent_per_epoch() {
    let mut guard = ReplayGuard::new();
    assert!(guard.check(1, 1, 0)); // epoch 0
    assert!(guard.check(1, 1, 1)); // epoch 1 — different epoch
    assert!(!guard.check(1, 1, 0)); // epoch 0 — replay
}

#[test]
fn replay_guard_reset_allows_reuse() {
    let mut guard = ReplayGuard::new();
    assert!(guard.check(1, 1, 0));
    guard.reset();
    assert!(guard.check(1, 1, 0)); // accepted after reset
}

// ── Fingerprint / SAS Security ─────────────────────────────────────────────

#[test]
fn combined_fingerprint_is_order_independent() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp_ab = compute_combined_fingerprint(&alice.public(), &bob.public());
    let fp_ba = compute_combined_fingerprint(&bob.public(), &alice.public());
    assert_eq!(fp_ab, fp_ba);
}

#[test]
fn different_keys_produce_different_fingerprints() {
    let alice1 = KeyPair::generate();
    let alice2 = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp1 = compute_combined_fingerprint(&alice1.public(), &bob.public());
    let fp2 = compute_combined_fingerprint(&alice2.public(), &bob.public());
    assert_ne!(fp1, fp2);
}

#[test]
fn sas_string_is_human_readable() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp = compute_combined_fingerprint(&alice.public(), &bob.public());
    let sas = fingerprint_to_sas_string(&fp);
    // SAS should be 6 words separated by spaces
    let words: Vec<&str> = sas.split_whitespace().collect();
    assert_eq!(words.len(), 6);
    // Each word should be lowercase alphabetic
    for word in &words {
        assert!(word.chars().all(|c| c.is_alphabetic() && c.is_lowercase()));
    }
}

#[test]
fn same_keys_produce_same_sas() {
    let alice = KeyPair::generate();
    let bob = KeyPair::generate();
    let fp = compute_combined_fingerprint(&alice.public(), &bob.public());
    let sas1 = fingerprint_to_sas_string(&fp);
    let sas2 = fingerprint_to_sas_string(&fp);
    assert_eq!(sas1, sas2);
}

// ── Trusted Peers (TOFU) Security ──────────────────────────────────────────

#[test]
fn trusted_peers_persistence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_peers");

    // First instance: trust a peer
    {
        let mut peers = TrustedPeers::load_from(&path).unwrap();
        let key = [1u8; 32];
        peers.trust("test-device", &key).unwrap();
    }

    // Second instance: peer should be trusted
    {
        let peers = TrustedPeers::load_from(&path).unwrap();
        let key = [1u8; 32];
        assert!(peers.is_trusted("test-device", &key));
    }
}

#[test]
fn trusted_peers_rejects_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_peers");

    let peers = TrustedPeers::load_from(&path).unwrap();
    let key = [99u8; 32];
    assert!(!peers.is_trusted("unknown-device", &key));
}

#[test]
fn trusted_peers_remove() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trusted_peers");

    let mut peers = TrustedPeers::load_from(&path).unwrap();
    let key = [1u8; 32];
    peers.trust("test", &key).unwrap();

    peers.remove("test").unwrap();

    let peers2 = TrustedPeers::load_from(&path).unwrap();
    assert!(!peers2.is_trusted("test", &key));
}
