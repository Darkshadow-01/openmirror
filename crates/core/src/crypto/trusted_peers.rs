// Trusted peer persistence for TOFU (Trust On First Use).
// Stores E25519 public keys of trusted peers in ~/.openmirror/trusted_peers.
// First connection shows SAS → user confirms → peer stored.
// Subsequent connections auto-trust if pubkey matches.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::CryptoError;

/// Persistent store for trusted peer identities (E25519 public keys).
pub struct TrustedPeers {
    path: PathBuf,
    entries: HashMap<String, [u8; 32]>,
}

impl TrustedPeers {
    /// Load trusted peers from default path.
    pub fn load() -> Result<Self, CryptoError> {
        Self::load_from(&Self::file_path())
    }

    /// Load from a specific path.
    pub fn load_from(path: &Path) -> Result<Self, CryptoError> {
        let mut entries = HashMap::new();

        if let Ok(contents) = fs::read_to_string(path) {
            for line in contents.lines() {
                let parts: Vec<&str> = line.splitn(2, ' ').collect();
                if parts.len() == 2 {
                    if let Ok(bytes) = hex::decode(parts[1]) {
                        if bytes.len() == 32 {
                            let mut key = [0u8; 32];
                            key.copy_from_slice(&bytes);
                            entries.insert(parts[0].to_string(), key);
                        }
                    }
                }
            }
        }

        Ok(Self {
            path: path.to_path_buf(),
            entries,
        })
    }

    /// Check if a peer's public key is trusted.
    pub fn is_trusted(&self, peer_name: &str, pubkey: &[u8; 32]) -> bool {
        self.entries.get(peer_name).map_or(false, |s| s == pubkey)
    }

    /// Trust a peer: store its public key.
    pub fn trust(&mut self, peer_name: &str, pubkey: &[u8; 32]) -> Result<(), CryptoError> {
        self.entries.insert(peer_name.to_string(), *pubkey);
        self.save()
    }

    /// Remove a peer from trusted list.
    pub fn remove(&mut self, peer_name: &str) -> Result<(), CryptoError> {
        self.entries.remove(peer_name);
        self.save()
    }

    /// List all trusted peer names.
    pub fn list(&self) -> Vec<&str> {
        self.entries.keys().map(|s| s.as_str()).collect()
    }

    fn save(&self) -> Result<(), CryptoError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }

        let content: String = self
            .entries
            .iter()
            .map(|(k, v)| format!("{k} {}\n", hex::encode(v)))
            .collect();

        fs::write(&self.path, content)?;

        // Restrict permissions: 0600 for file
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }

        Ok(())
    }

    fn file_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".openmirror")
            .join("trusted_peers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_peers() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trusted_peers");
        (dir, path)
    }

    #[test]
    fn test_trust_and_verify() {
        let (_dir, path) = temp_peers();
        let mut peers = TrustedPeers::load_from(&path).unwrap();

        let key = [0xAB; 32];
        assert!(!peers.is_trusted("device1", &key));

        peers.trust("device1", &key).unwrap();
        assert!(peers.is_trusted("device1", &key));
        assert!(!peers.is_trusted("device1", &[0xCD; 32]));
        assert!(!peers.is_trusted("device2", &key));

        // Reload from disk
        let reloaded = TrustedPeers::load_from(&path).unwrap();
        assert!(reloaded.is_trusted("device1", &key));
    }

    #[test]
    fn test_remove() {
        let (_dir, path) = temp_peers();
        let mut peers = TrustedPeers::load_from(&path).unwrap();

        let key = [0xAB; 32];
        peers.trust("device1", &key).unwrap();
        assert!(peers.is_trusted("device1", &key));

        peers.remove("device1").unwrap();
        assert!(!peers.is_trusted("device1", &key));
    }

    #[test]
    fn test_malformed_lines_ignored() {
        let (_dir, path) = temp_peers();
        fs::write(&path, "valid aabbccdd00112233aabbccdd00112233aabbccdd00112233aabbccdd00112233\nbad nothex\nshort aa\nextra a b\n").unwrap();

        let peers = TrustedPeers::load_from(&path).unwrap();
        assert_eq!(peers.list().len(), 1);
        assert!(peers.is_trusted(
            "valid",
            &hex::decode("aabbccdd00112233aabbccdd00112233aabbccdd00112233aabbccdd00112233").unwrap()[..].try_into().unwrap()
        ));
    }

    #[test]
    fn test_empty_file() {
        let (_dir, path) = temp_peers();
        fs::write(&path, "").unwrap();
        let peers = TrustedPeers::load_from(&path).unwrap();
        assert!(peers.list().is_empty());
    }

    #[test]
    fn test_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nonexistent");
        let peers = TrustedPeers::load_from(&path).unwrap();
        assert!(peers.list().is_empty());
    }
}
