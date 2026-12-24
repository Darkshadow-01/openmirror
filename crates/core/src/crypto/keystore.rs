// OS keychain integration for desktop identity persistence (TOFU).
// Stores the X25519 private key in the OS keychain so the desktop
// has a stable identity across sessions.

use crate::crypto::keypair::KeyPair;
use crate::error::CryptoError;

/// Service name for keychain entries.
const SERVICE: &str = "openmirror";
/// Username for the desktop identity key.
const IDENTITY_KEY: &str = "desktop-identity";

/// Check the OS keychain is reachable without reading or creating the
/// identity. `NoEntry` means the keychain works; the identity is created on
/// first connect.
pub fn probe_keychain() -> Result<(), CryptoError> {
    let entry =
        keyring::Entry::new(SERVICE, IDENTITY_KEY).map_err(|_| CryptoError::KeyDerivationFailed)?;
    match entry.get_password() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err(CryptoError::KeyDerivationFailed),
    }
}

/// Persistent desktop identity stored in OS keychain.
pub struct IdentityStore {
    entry: keyring::Entry,
}

impl IdentityStore {
    /// Open (or create) the keychain entry for the desktop identity.
    pub fn new() -> Result<Self, CryptoError> {
        let entry = keyring::Entry::new(SERVICE, IDENTITY_KEY)
            .map_err(|_| CryptoError::KeyDerivationFailed)?;
        Ok(Self { entry })
    }

    /// Load the persisted identity, or generate a new one and persist it.
    pub fn load_or_generate(&self) -> Result<KeyPair, CryptoError> {
        match self.entry.get_password() {
            Ok(encoded) => {
                let bytes =
                    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &encoded)
                        .map_err(|_| CryptoError::KeyDerivationFailed)?;
                if bytes.len() != 32 {
                    return Err(CryptoError::KeyDerivationFailed);
                }
                let mut key_bytes = [0u8; 32];
                key_bytes.copy_from_slice(&bytes);
                Ok(KeyPair::from_private_bytes(key_bytes))
            }
            Err(keyring::Error::NoEntry) => {
                // No existing key — generate and persist
                let kp = KeyPair::generate();
                let encoded = base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    kp.private().as_bytes(),
                );
                self.entry
                    .set_password(&encoded)
                    .map_err(|_| CryptoError::KeyDerivationFailed)?;
                Ok(kp)
            }
            Err(_) => Err(CryptoError::KeyDerivationFailed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_uses_native_store_not_ephemeral_mock() {
        let entry = keyring::Entry::new("openmirror", "backend-probe").expect("entry");
        assert!(
            entry
                .get_credential()
                .downcast_ref::<keyring::mock::MockCredential>()
                .is_none(),
            "keyring fell back to the mock store; TOFU identity would regenerate each session"
        );
    }

    #[test]
    fn load_or_generate_round_trips_identity() {
        let entry =
            keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        let store = IdentityStore { entry };

        let first = store.load_or_generate().expect("first load");
        let second = store.load_or_generate().expect("second load");

        assert_eq!(first.public(), second.public());
    }

    #[test]
    #[ignore = "requires a running Secret Service; run in CI with gnome-keyring"]
    fn keyring_native_round_trips_identity() {
        let entry = keyring::Entry::new("openmirror-test", "native-round-trip").expect("entry");
        let store = IdentityStore { entry };

        let _ = store.entry.delete_credential();
        let first = store.load_or_generate().expect("first load");
        let second = store.load_or_generate().expect("second load");
        let _ = store.entry.delete_credential();

        assert_eq!(first.public(), second.public());
    }
}
