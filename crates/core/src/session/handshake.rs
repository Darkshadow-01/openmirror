use crate::crypto::fingerprint::{
    compute_combined_fingerprint, fingerprint_to_sas_string, Fingerprint,
};
use crate::crypto::kdf::{derive_session_keys, EncryptionKey};
use crate::crypto::kex::compute_shared_secret;
use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::error::CryptoError;
use crate::protocol::handshake::HandshakePayload;

pub type SasFingerprint = String;

pub struct HandshakeState {
    local_kp: KeyPair,
    remote_pubkey: Option<PublicKey>,
    session_keys: Option<(EncryptionKey, EncryptionKey)>,
    combined_fp: Option<Fingerprint>,
}

impl HandshakeState {
    pub fn new() -> Self {
        Self {
            local_kp: KeyPair::generate(),
            remote_pubkey: None,
            session_keys: None,
            combined_fp: None,
        }
    }

    pub fn build_hello(
        &self,
        session_id: &str,
        capabilities: u32,
        device_info: &str,
    ) -> HandshakePayload {
        HandshakePayload {
            version: 1,
            public_key: self.local_kp.public().as_bytes().to_vec(),
            capabilities,
            device_info: device_info.to_string(),
            session_id: session_id.to_string(),
        }
    }

    pub fn process_hello(
        &mut self,
        payload: &HandshakePayload,
    ) -> Result<(EncryptionKey, EncryptionKey, SasFingerprint), CryptoError> {
        let remote = PublicKey::from_slice(&payload.public_key)?;
        self.remote_pubkey = Some(remote);

        let shared = compute_shared_secret(
            self.local_kp.private(),
            self.remote_pubkey.as_ref().unwrap(),
        )?;
        let (d2s, s2d) = derive_session_keys(&shared)?;

        let fp = compute_combined_fingerprint(
            &self.local_kp.public,
            self.remote_pubkey.as_ref().unwrap(),
        );
        self.combined_fp = Some(fp);
        self.session_keys = Some((d2s.clone(), s2d.clone()));

        let sas = fingerprint_to_sas_string(&fp);
        Ok((d2s, s2d, sas))
    }

    pub fn combined_fingerprint(&self) -> Option<&Fingerprint> {
        self.combined_fp.as_ref()
    }

    pub fn session_keys(&self) -> Option<&(EncryptionKey, EncryptionKey)> {
        self.session_keys.as_ref()
    }
}

impl Default for HandshakeState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use crate::crypto::keypair::KeyPair as Kp;

    #[test]
    fn test_handshake_round_trip() {
        let mut alice = HandshakeState::new();
        let mut bob = HandshakeState::new();

        let hello_alice = alice.build_hello("sess1", 3, "desktop");
        let hello_bob = bob.build_hello("sess1", 3, "android");

        let (alice_d2s, alice_s2d, alice_sas) = alice.process_hello(&hello_bob).unwrap();
        let (bob_d2s, bob_s2d, bob_sas) = bob.process_hello(&hello_alice).unwrap();

        // Both sides derive same keys from the same shared secret
        assert_eq!(alice_d2s.as_bytes(), bob_d2s.as_bytes());
        assert_eq!(alice_s2d.as_bytes(), bob_s2d.as_bytes());
        assert_eq!(alice_sas, bob_sas);
        // 6-word SAS: each word is separated by space, so 6 words = 5 spaces + 6 words
        let word_count = alice_sas.split_whitespace().count();
        assert_eq!(word_count, 6);
    }

    #[test]
    fn test_invalid_key_rejected() {
        let mut alice = HandshakeState::new();
        let bad = HandshakePayload {
            version: 1,
            public_key: vec![0u8; 16],
            capabilities: 0,
            device_info: String::new(),
            session_id: String::new(),
        };
        assert!(alice.process_hello(&bad).is_err());
    }
}
