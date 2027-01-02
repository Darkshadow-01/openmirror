use base64::Engine;
use openmirror_core::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use openmirror_core::crypto::fingerprint::{
    compute_combined_fingerprint, fingerprint_to_sas_string,
};
use openmirror_core::crypto::kdf::derive_session_keys;
use openmirror_core::crypto::kex::compute_shared_secret;
use openmirror_core::crypto::keypair::{KeyPair, PublicKey};

fn b64(s: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(s).unwrap()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn fixed_keypair(hex_private: &str) -> KeyPair {
    let bytes: [u8; 32] = hex(hex_private).try_into().unwrap();
    KeyPair::from_private_bytes(bytes)
}

#[test]
fn shared_secret_and_session_keys_match_cross_language_vector() {
    let v: serde_json::Value = serde_json::from_str(include_str!("crypto-vectors.json")).unwrap();
    let alice = fixed_keypair(v["alice_private_hex"].as_str().unwrap());
    let bob = fixed_keypair(v["bob_private_hex"].as_str().unwrap());

    assert_eq!(
        alice.public().as_bytes(),
        b64(v["alice_public_base64"].as_str().unwrap()).as_slice()
    );
    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    assert_eq!(
        shared.as_bytes(),
        b64(v["shared_secret_base64"].as_str().unwrap()).as_slice()
    );
    let (d2s, s2d) = derive_session_keys(&shared).unwrap();
    assert_eq!(
        d2s.as_bytes(),
        b64(v["d2s_key_base64"].as_str().unwrap()).as_slice()
    );
    assert_eq!(
        s2d.as_bytes(),
        b64(v["s2d_key_base64"].as_str().unwrap()).as_slice()
    );
}

#[test]
fn low_order_x25519_public_key_is_rejected() {
    let v: serde_json::Value = serde_json::from_str(include_str!("crypto-vectors.json")).unwrap();
    let alice = fixed_keypair(v["alice_private_hex"].as_str().unwrap());
    let low_order =
        PublicKey::from_slice(&b64(v["low_order_public_key_base64"].as_str().unwrap())).unwrap();
    assert!(compute_shared_secret(alice.private(), &low_order).is_err());
}

#[test]
fn sas_and_aead_match_vector() {
    let v: serde_json::Value = serde_json::from_str(include_str!("crypto-vectors.json")).unwrap();
    let alice = fixed_keypair(v["alice_private_hex"].as_str().unwrap());
    let bob = fixed_keypair(v["bob_private_hex"].as_str().unwrap());
    let fp = compute_combined_fingerprint(&alice.public(), &bob.public());
    assert_eq!(
        hex::encode(fp.as_bytes()),
        v["combined_fingerprint_hex"].as_str().unwrap()
    );
    assert_eq!(
        fingerprint_to_sas_string(&fp),
        v["sas_words"].as_str().unwrap()
    );

    let shared = compute_shared_secret(alice.private(), &bob.public()).unwrap();
    let (d2s, _) = derive_session_keys(&shared).unwrap();
    let nonce_bytes: [u8; 12] = hex(v["aead_encrypt"]["nonce_hex"].as_str().unwrap())
        .try_into()
        .unwrap();
    let nonce = Nonce(nonce_bytes);
    let aad = b64(v["aead_encrypt"]["aad_base64"].as_str().unwrap());
    let plaintext = b64(v["aead_encrypt"]["plaintext_base64"].as_str().unwrap());
    let ct = encrypt(&d2s, &nonce, &aad, &plaintext).unwrap();
    assert_eq!(
        ct.data,
        b64(v["aead_encrypt"]["ciphertext_data_base64"]
            .as_str()
            .unwrap())
    );
    assert_eq!(
        hex::encode(ct.tag),
        v["aead_encrypt"]["ciphertext_tag_hex"].as_str().unwrap()
    );
    assert_eq!(decrypt(&d2s, &nonce, &aad, &ct).unwrap(), plaintext);

    let mut tampered = ct.clone();
    tampered.tag[0] ^= 1;
    assert!(decrypt(&d2s, &nonce, &aad, &tampered).is_err());
    let _ = Ciphertext::new(vec![], [0u8; 16]);
}
