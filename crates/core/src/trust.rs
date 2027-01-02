// Locally pinned Trust records. Host stores trusted Companions; Companion stores trusted Hosts.
// Only public identity keys are stored here, never private keys.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::codec::b64_public_key;
use crate::crypto::keypair::PublicKey;
use crate::error::ProtocolError;

pub const TRUST_FILE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub address: String,
    pub port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedPeer {
    #[serde(with = "b64_public_key")]
    pub public_key: PublicKey,
    pub name: String,
    pub endpoint: Option<Endpoint>,
    pub paired_at: u64,
}

pub trait TrustStore {
    fn add(&mut self, peer: TrustedPeer) -> Result<(), ProtocolError>;
    fn get(&self, public_key: &PublicKey) -> Option<TrustedPeer>;
    fn list(&self) -> Vec<TrustedPeer>;
    fn remove(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError>;

    fn contains(&self, public_key: &PublicKey) -> bool {
        self.get(public_key).is_some()
    }

    fn forget(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError> {
        self.remove(public_key)
    }
}

#[derive(Default)]
pub struct InMemoryTrustStore {
    peers: HashMap<PublicKey, TrustedPeer>,
}

impl InMemoryTrustStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TrustStore for InMemoryTrustStore {
    fn add(&mut self, peer: TrustedPeer) -> Result<(), ProtocolError> {
        self.peers.insert(peer.public_key, peer);
        Ok(())
    }

    fn get(&self, public_key: &PublicKey) -> Option<TrustedPeer> {
        self.peers.get(public_key).cloned()
    }

    fn list(&self) -> Vec<TrustedPeer> {
        sorted_peers(&self.peers)
    }

    fn remove(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError> {
        Ok(self.peers.remove(public_key).is_some())
    }
}

/// Versioned JSON file store. Writes atomically through a temp file and restricts file mode to
/// 0600 on Unix.
pub struct FileTrustStore {
    path: PathBuf,
    peers: HashMap<PublicKey, TrustedPeer>,
}

impl FileTrustStore {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, ProtocolError> {
        let path = path.into();
        let peers = if path.exists() {
            let bytes = std::fs::read(&path)?;
            let file: TrustFile = serde_json::from_slice(&bytes)?;
            if file.version != TRUST_FILE_VERSION {
                return Err(ProtocolError::Serialization(format!(
                    "unsupported trust file version {}",
                    file.version
                )));
            }
            let mut peers = HashMap::new();
            for peer in file.peers {
                peers.insert(peer.public_key, peer);
            }
            peers
        } else {
            HashMap::new()
        };
        Ok(Self { path, peers })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn save_peers(&self, peers: &HashMap<PublicKey, TrustedPeer>) -> Result<(), ProtocolError> {
        let file = TrustFile {
            version: TRUST_FILE_VERSION,
            peers: sorted_peers(peers),
        };
        let data = serde_json::to_vec_pretty(&file)?;
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let tmp = self.path.with_extension("tmp");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // A stale temp file may have broad permissions; restrict before writing any data.
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&data)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

impl TrustStore for FileTrustStore {
    fn add(&mut self, peer: TrustedPeer) -> Result<(), ProtocolError> {
        let mut next = self.peers.clone();
        next.insert(peer.public_key, peer);
        self.save_peers(&next)?;
        self.peers = next;
        Ok(())
    }

    fn get(&self, public_key: &PublicKey) -> Option<TrustedPeer> {
        self.peers.get(public_key).cloned()
    }

    fn list(&self) -> Vec<TrustedPeer> {
        sorted_peers(&self.peers)
    }

    fn remove(&mut self, public_key: &PublicKey) -> Result<bool, ProtocolError> {
        if !self.peers.contains_key(public_key) {
            return Ok(false);
        }
        let mut next = self.peers.clone();
        next.remove(public_key);
        self.save_peers(&next)?;
        self.peers = next;
        Ok(true)
    }
}

#[derive(Serialize, Deserialize)]
struct TrustFile {
    version: u32,
    peers: Vec<TrustedPeer>,
}

fn sorted_peers(peers: &HashMap<PublicKey, TrustedPeer>) -> Vec<TrustedPeer> {
    let mut list: Vec<TrustedPeer> = peers.values().cloned().collect();
    list.sort_by(|a, b| a.public_key.as_bytes().cmp(b.public_key.as_bytes()));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::keypair::KeyPair;

    fn peer(name: &str) -> TrustedPeer {
        TrustedPeer {
            public_key: KeyPair::generate().public(),
            name: name.into(),
            endpoint: None,
            paired_at: 100,
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_store_restricts_temp_and_final_permissions() {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!(
            "openmirror-trust-perms-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("trust.json");
        // Stale temp file with broad permissions from an older version/crash.
        let tmp = path.with_extension("tmp");
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&tmp)
            .unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut store = FileTrustStore::open(&path).unwrap();
        let peer = peer("phone");
        store.add(peer).unwrap();
        assert!(!tmp.exists());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "final trust file must be owner-only");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn in_memory_add_get_list_remove() {
        let mut store = InMemoryTrustStore::new();
        let a = peer("a");
        let b = peer("b");
        store.add(a.clone()).unwrap();
        store.add(b.clone()).unwrap();
        assert!(store.contains(&a.public_key));
        assert_eq!(store.get(&a.public_key), Some(a.clone()));
        assert_eq!(store.list().len(), 2);
        assert!(store.forget(&a.public_key).unwrap());
        assert!(!store.forget(&a.public_key).unwrap());
        assert_eq!(store.list(), vec![b]);
    }

    #[test]
    fn file_store_failed_add_and_remove_leave_memory_and_disk_consistent() {
        let dir = std::env::temp_dir().join(format!(
            "openmirror-trust-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("trust.json");
        let first = peer("first");
        let second = peer("second");
        let mut store = FileTrustStore::open(&path).unwrap();
        store.add(first.clone()).unwrap();

        // A non-empty directory at the temp path makes the atomic save fail reliably.
        let tmp = path.with_extension("tmp");
        std::fs::create_dir_all(tmp.join("blocker")).unwrap();
        std::fs::write(tmp.join("blocker/stale"), b"stale").unwrap();

        assert!(store.add(second.clone()).is_err());
        assert_eq!(store.get(&second.public_key), None);
        assert_eq!(store.list(), vec![first.clone()]);
        let reopened = FileTrustStore::open(&path).unwrap();
        assert_eq!(reopened.list(), vec![first.clone()]);

        assert!(store.remove(&first.public_key).is_err());
        assert_eq!(store.get(&first.public_key), Some(first.clone()));
        let reopened = FileTrustStore::open(&path).unwrap();
        assert_eq!(reopened.get(&first.public_key), Some(first.clone()));

        std::fs::remove_dir_all(&tmp).unwrap();
        assert!(store.remove(&first.public_key).unwrap());
        assert!(FileTrustStore::open(&path).unwrap().list().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_store_rejects_malformed_and_unsupported_files_without_overwriting() {
        let dir = std::env::temp_dir().join(format!(
            "openmirror-trust-corrupt-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("trust.json");
        for content in [
            "{not json}",
            r#"{"version":2,"peers":[]}"#,
            r#"{"version":1,"peers":[{"public_key":"bad"}]}"#,
        ] {
            std::fs::write(&path, content).unwrap();
            assert!(
                FileTrustStore::open(&path).is_err(),
                "must reject {content}"
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
