//! Persistent Host identity keypair, stored separately from the Trust store.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use openmirror_core::crypto::keypair::{KeyPair, PRIVATE_KEY_LEN};

const IDENTITY_FILE: &str = "host-identity.key";

pub struct HostIdentity {
    pub keypair: KeyPair,
    pub path: PathBuf,
}

impl HostIdentity {
    pub fn load_or_generate(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }

        let path = dir.join(IDENTITY_FILE);
        if path.exists() {
            let bytes = std::fs::read(&path)?;
            if bytes.len() != PRIVATE_KEY_LEN {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "host identity key must be exactly 32 bytes",
                ));
            }
            let mut raw = [0u8; PRIVATE_KEY_LEN];
            raw.copy_from_slice(&bytes);
            return Ok(Self {
                keypair: KeyPair::from_private_bytes(raw),
                path,
            });
        }

        let keypair = KeyPair::generate();
        write_private_file(&path, keypair.private().as_bytes())?;
        Ok(Self { keypair, path })
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "openmirror-identity-test-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn identity_keypair_persists_privately() {
        let dir = temp_dir();
        let first = HostIdentity::load_or_generate(&dir).unwrap();
        assert_eq!(std::fs::read(&first.path).unwrap().len(), PRIVATE_KEY_LEN);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&first.path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let public = first.keypair.public();
        drop(first);

        let second = HostIdentity::load_or_generate(&dir).unwrap();
        assert_eq!(second.keypair.public(), public);
        assert_eq!(second.keypair.private().as_bytes().len(), PRIVATE_KEY_LEN);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_identity_file_is_rejected() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(IDENTITY_FILE), [1u8; 8]).unwrap();
        assert!(HostIdentity::load_or_generate(&dir).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
