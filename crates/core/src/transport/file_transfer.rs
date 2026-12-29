// Phase 2f (#68): resumable, SHA-256-verified, rate-paced file transfer
// (PHASE_2 §3 stream 6). Mirrors the Android `FileTransfer.kt` state machines:
// header/chunk/hash frames are bincode codecs from `protocol::continuity`;
// `FileTransferSender`/`FileTransferReceiver` never touch the wire so the
// ordering, resume and integrity checks are testable without QUIC.
//
// Security: a received file only becomes visible at its final path after the
// whole-file SHA-256 matches the header digest; on any mismatch the `.part`
// file is deleted. The sender refuses to start when the caller-supplied
// digest does not match the bytes.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::ProtocolError;
use crate::protocol::continuity::{
    validate_file_name, FileChunk, FileHashHeader, FileResume, FileTransferHeader,
    FILE_CHUNK_DEFAULT_BYTES, FILE_CHUNK_MAX_BYTES, FILE_SHA256_LEN,
};

/// Sanity cap on a single transfer (same bound as the Android agent).
pub const FILE_TRANSFER_MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// Default background transfer ceiling (Mbps). Keeps file traffic from
/// starving video/input on the same LAN link; clamped to 1..=25.
pub const DEFAULT_TRANSFER_RATE_MBPS: u32 = 16;
pub const MIN_TRANSFER_RATE_MBPS: u32 = 1;
pub const MAX_TRANSFER_RATE_MBPS: u32 = 25;

fn invalid(message: impl Into<String>) -> ProtocolError {
    ProtocolError::InvalidFrame(message.into())
}

fn io_error(context: &str, error: impl std::fmt::Display) -> ProtocolError {
    ProtocolError::InvalidFrame(format!("file transfer {context}: {error}"))
}

/// Simple deterministic pacing for background file chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferRate {
    mbps: u32,
}

impl TransferRate {
    pub fn from_mbps(mbps: u32) -> Self {
        Self {
            mbps: mbps.clamp(MIN_TRANSFER_RATE_MBPS, MAX_TRANSFER_RATE_MBPS),
        }
    }

    pub const fn mbps(self) -> u32 {
        self.mbps
    }

    /// Time to wait after sending `bytes` so the average rate stays at or
    /// below `mbps` (1 Mbps = 1_000_000 bits/s).
    pub const fn delay_for(self, bytes: usize) -> Duration {
        let bits = (bytes as u64).saturating_mul(8);
        let nanos = bits.saturating_mul(1_000_000_000) / ((self.mbps as u64) * 1_000_000);
        Duration::from_nanos(nanos)
    }
}

pub fn file_sha256(data: &[u8]) -> [u8; FILE_SHA256_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn file_sha256_hex(data: &[u8]) -> String {
    hex::encode(file_sha256(data))
}

/// Validate a caller-supplied SHA-256 hex digest against the actual bytes.
pub fn verify_file_digest(data: &[u8], sha256_hex: &str) -> Result<[u8; FILE_SHA256_LEN], String> {
    let digest = sha256_hex.trim().to_ascii_lowercase();
    if digest.len() != FILE_SHA256_LEN * 2 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha256 must be 64 hex characters".into());
    }
    let actual = file_sha256(data);
    if digest != hex::encode(actual) {
        return Err("sha256 does not match the file data".into());
    }
    Ok(actual)
}

/// Produces header/chunk/hash messages for one outgoing file held in memory.
pub struct FileTransferSender {
    transfer_id: u64,
    file_name: String,
    data: Vec<u8>,
    chunk_size: u32,
    sha256: [u8; FILE_SHA256_LEN],
}

impl FileTransferSender {
    pub fn new(
        transfer_id: u64,
        file_name: impl Into<String>,
        data: Vec<u8>,
        chunk_size: Option<u32>,
        expected_sha256: Option<[u8; FILE_SHA256_LEN]>,
    ) -> Result<Self, ProtocolError> {
        let file_name = file_name.into();
        validate_file_name(&file_name)?;
        if data.len() as u64 > FILE_TRANSFER_MAX_BYTES {
            return Err(invalid("file exceeds maximum transfer size"));
        }
        let chunk_size = chunk_size.unwrap_or(FILE_CHUNK_DEFAULT_BYTES as u32);
        if chunk_size == 0 || chunk_size as usize > FILE_CHUNK_MAX_BYTES {
            return Err(invalid("file chunk_size out of bounds"));
        }
        let sha256 = file_sha256(&data);
        if let Some(expected) = expected_sha256 {
            if expected != sha256 {
                return Err(invalid("file sha256 does not match data"));
            }
        }
        Ok(Self {
            transfer_id,
            file_name,
            data,
            chunk_size,
            sha256,
        })
    }

    pub const fn transfer_id(&self) -> u64 {
        self.transfer_id
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub const fn total_size(&self) -> u64 {
        self.data.len() as u64
    }

    pub const fn sha256(&self) -> [u8; FILE_SHA256_LEN] {
        self.sha256
    }

    pub fn header(&self, resume_offset: u64) -> Result<FileTransferHeader, ProtocolError> {
        let header = FileTransferHeader {
            transfer_id: self.transfer_id,
            file_name: self.file_name.clone(),
            total_size: self.total_size(),
            chunk_size: self.chunk_size,
            resume_offset,
            sha256: self.sha256,
        };
        header.validate()?;
        Ok(header)
    }

    /// Next chunk at `offset`, or `None` at end of file.
    pub fn chunk_at(&self, offset: u64) -> Option<FileChunk> {
        let len = self.data.len() as u64;
        if offset >= len {
            return None;
        }
        let end = (offset + self.chunk_size as u64).min(len);
        Some(FileChunk {
            transfer_id: self.transfer_id,
            offset,
            data: self.data[offset as usize..end as usize].to_vec(),
        })
    }

    /// SHA-256 of the file prefix `[0, offset)` for resume handshakes.
    pub fn hash_at(&self, offset: u64) -> Option<FileHashHeader> {
        let len = self.data.len() as u64;
        if offset > len {
            return None;
        }
        let mut hasher = Sha256::new();
        hasher.update(&self.data[..offset as usize]);
        Some(FileHashHeader {
            transfer_id: self.transfer_id,
            offset,
            sha256: hasher.finalize().into(),
        })
    }
}

/// Receives one transfer into `dir/<name>.part`, verifies the whole-file
/// SHA-256, and only then renames it into place.
pub struct FileTransferReceiver {
    transfer_id: u64,
    file_name: String,
    total_size: u64,
    chunk_size: u32,
    expected_sha256: [u8; FILE_SHA256_LEN],
    received: u64,
    hasher: Sha256,
    part_path: PathBuf,
    meta_path: PathBuf,
    final_path: PathBuf,
    file: Option<File>,
}

impl FileTransferReceiver {
    pub fn start(header: &FileTransferHeader, dir: &Path) -> Result<Self, ProtocolError> {
        header.validate()?;
        if header.total_size > FILE_TRANSFER_MAX_BYTES {
            return Err(invalid("file exceeds maximum transfer size"));
        }
        fs::create_dir_all(dir).map_err(|e| io_error("create dir", e))?;
        let final_path = dir.join(&header.file_name);
        let part_path = dir.join(format!("{}.part", header.file_name));
        let meta_path = dir.join(format!("{}.part.meta", header.file_name));
        let meta = format!("{}:{}", hex::encode(header.sha256), header.total_size);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part_path)
            .map_err(|e| io_error("open partial", e))?;

        let existing = file
            .metadata()
            .map_err(|e| io_error("stat partial", e))?
            .len();
        // An interrupted transfer with the same file leaves a `.part` and a
        // sidecar digest/size tag. The sender starts at 0 and learns the
        // receiver's offset from FileResume; only trust the partial when the
        // sidecar proves it belongs to this file.
        let sidecar_matches =
            existing > 0 && fs::read_to_string(&meta_path).ok().as_deref() == Some(meta.as_str());
        let resume_from = if header.resume_offset > 0 {
            if existing < header.resume_offset {
                return Err(invalid("partial file is shorter than resume_offset"));
            }
            header.resume_offset
        } else if sidecar_matches {
            existing.min(header.total_size)
        } else {
            0
        };
        if existing > resume_from {
            file.set_len(resume_from)
                .map_err(|e| io_error("truncate partial", e))?;
        }
        fs::write(&meta_path, &meta).map_err(|e| io_error("write partial metadata", e))?;

        let mut hasher = Sha256::new();
        let mut consumed = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        while consumed < resume_from {
            let want = (resume_from - consumed).min(buf.len() as u64) as usize;
            file.read_exact(&mut buf[..want])
                .map_err(|e| io_error("read partial", e))?;
            hasher.update(&buf[..want]);
            consumed += want as u64;
        }
        file.seek(SeekFrom::End(0))
            .map_err(|e| io_error("seek partial", e))?;

        Ok(Self {
            transfer_id: header.transfer_id,
            file_name: header.file_name.clone(),
            total_size: header.total_size,
            chunk_size: header.chunk_size,
            expected_sha256: header.sha256,
            received: resume_from,
            hasher,
            part_path,
            meta_path,
            final_path,
            file: Some(file),
        })
    }

    pub const fn transfer_id(&self) -> u64 {
        self.transfer_id
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub const fn total_size(&self) -> u64 {
        self.total_size
    }

    pub const fn received(&self) -> u64 {
        self.received
    }

    pub const fn is_complete(&self) -> bool {
        self.received == self.total_size
    }

    pub fn resume_message(&self) -> FileResume {
        FileResume {
            transfer_id: self.transfer_id,
            next_offset: self.received,
        }
    }

    pub fn on_chunk(&mut self, chunk: &FileChunk) -> Result<(), ProtocolError> {
        chunk.validate()?;
        if chunk.transfer_id != self.transfer_id {
            return Err(invalid("file chunk transfer_id mismatch"));
        }
        if chunk.offset != self.received {
            return Err(invalid("file chunk offset out of order"));
        }
        if chunk.data.len() > self.chunk_size as usize {
            return Err(invalid("file chunk exceeds negotiated chunk_size"));
        }
        if self.received > self.total_size - chunk.data.len() as u64 {
            return Err(invalid("file chunk exceeds total_size"));
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| invalid("file receiver closed"))?;
        file.write_all(&chunk.data)
            .map_err(|e| io_error("write partial", e))?;
        self.hasher.update(&chunk.data);
        self.received += chunk.data.len() as u64;
        Ok(())
    }

    /// Verify the sender's SHA-256 of everything received so far.
    pub fn on_hash(&self, hash: &FileHashHeader) -> bool {
        hash.transfer_id == self.transfer_id
            && hash.offset == self.received
            && hash.sha256 == self.hasher.clone().finalize().as_slice()
    }

    /// Finish: verify the whole-file digest, then move `.part` into place.
    /// Any mismatch deletes the partial file and returns an error.
    pub fn finish(mut self) -> Result<PathBuf, ProtocolError> {
        if !self.is_complete() {
            self.abort();
            return Err(invalid("file transfer incomplete"));
        }
        let digest: [u8; FILE_SHA256_LEN] = self.hasher.clone().finalize().into();
        if digest != self.expected_sha256 {
            self.abort();
            return Err(invalid("file sha256 verification failed"));
        }
        if let Some(file) = self.file.take() {
            file.sync_all().map_err(|e| io_error("sync partial", e))?;
        }
        fs::rename(&self.part_path, &self.final_path).map_err(|e| {
            let _ = fs::remove_file(&self.part_path);
            let _ = fs::remove_file(&self.meta_path);
            io_error("finalize", e)
        })?;
        let _ = fs::remove_file(&self.meta_path);
        Ok(self.final_path)
    }

    /// Discard a failed transfer and delete its partial file.
    pub fn abort(mut self) {
        self.file.take();
        let _ = fs::remove_file(&self.part_path);
        let _ = fs::remove_file(&self.meta_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sender(data: &[u8]) -> FileTransferSender {
        FileTransferSender::new(7, "photo.bin", data.to_vec(), Some(4), None).unwrap()
    }

    #[test]
    fn sender_rejects_bad_names_digests_and_chunk_sizes() {
        for name in ["", ".", "..", "a/b", "a\\b", "bad\nname"] {
            assert!(
                FileTransferSender::new(1, name, b"x".to_vec(), None, None).is_err(),
                "{name:?} must be rejected"
            );
        }
        assert!(FileTransferSender::new(1, "ok.txt", vec![1, 2], Some(0), None).is_err());
        assert!(FileTransferSender::new(1, "ok.txt", vec![1, 2], Some(300_000), None).is_err());
        let wrong = file_sha256(b"other");
        assert!(FileTransferSender::new(1, "ok.txt", b"data".to_vec(), None, Some(wrong)).is_err());
    }

    #[test]
    fn verify_file_digest_matches_sha256_hex() {
        let data = b"hello openmirror";
        let hex = file_sha256_hex(data);
        assert_eq!(hex.len(), 64);
        assert!(verify_file_digest(data, &hex).is_ok());
        assert!(verify_file_digest(data, &hex.to_uppercase()).is_ok());
        assert!(verify_file_digest(b"tampered", &hex).is_err());
        assert!(verify_file_digest(data, "zzzz").is_err());
    }

    #[test]
    fn rate_pacing_math_is_bounded_to_1_25_mbps() {
        assert_eq!(TransferRate::from_mbps(0).mbps(), 1);
        assert_eq!(TransferRate::from_mbps(99).mbps(), 25);
        let rate = TransferRate::from_mbps(8);
        // 256 KiB = 2_097_152 bits / 8 Mbps = 262.144 ms.
        assert_eq!(rate.delay_for(262_144), Duration::from_micros(262_144));
        assert_eq!(TransferRate::from_mbps(16).delay_for(0), Duration::ZERO);
    }

    #[test]
    fn sender_receiver_round_trip_verifies_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"abcdefghij";
        let sender = sender(data);
        let header = sender.header(0).unwrap();
        let mut receiver = FileTransferReceiver::start(&header, dir.path()).unwrap();
        let mut offset = 0;
        while let Some(chunk) = sender.chunk_at(offset) {
            assert!(chunk.data.len() <= 4);
            receiver.on_chunk(&chunk).unwrap();
            offset += chunk.data.len() as u64;
        }
        assert!(receiver.is_complete());
        assert!(receiver.on_hash(&sender.hash_at(offset).unwrap()));
        let path = receiver.finish().unwrap();
        assert_eq!(fs::read(path).unwrap(), data);
        assert!(!dir.path().join("photo.bin.part").exists());
    }

    #[test]
    fn resumable_transfer_continues_from_verified_partial_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"0123456789";
        fs::write(dir.path().join("photo.bin.part"), b"012345").unwrap();

        let sender = sender(data);
        let header = sender.header(6).unwrap();
        let mut receiver = FileTransferReceiver::start(&header, dir.path()).unwrap();
        assert_eq!(receiver.received(), 6);
        assert_eq!(receiver.resume_message().next_offset, 6);
        // Prefix hash from the sender matches the partial on disk.
        assert!(receiver.on_hash(&sender.hash_at(6).unwrap()));

        while let Some(chunk) = sender.chunk_at(receiver.received()) {
            receiver.on_chunk(&chunk).unwrap();
        }
        let path = receiver.finish().unwrap();
        assert_eq!(fs::read(path).unwrap(), data);
    }

    #[test]
    fn receiver_resumes_tagged_partial_when_sender_starts_at_zero() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"0123456789";
        let sender = sender(data);
        // First attempt persists a partial prefix plus the sidecar tag.
        {
            let mut first = FileTransferReceiver::start(&sender.header(0).unwrap(), dir.path())
                .unwrap();
            first.on_chunk(&sender.chunk_at(0).unwrap()).unwrap();
            assert_eq!(first.received(), 4);
            // Drop the handle mid-transfer, as a disconnect would (no abort).
            drop(first);
        }
        let header = sender.header(0).unwrap();
        let mut resumed = FileTransferReceiver::start(&header, dir.path()).unwrap();
        assert_eq!(resumed.received(), 4);
        assert_eq!(resumed.resume_message().next_offset, 4);
        while let Some(chunk) = sender.chunk_at(resumed.received()) {
            resumed.on_chunk(&chunk).unwrap();
        }
        assert!(resumed.on_hash(&sender.hash_at(10).unwrap()));
        let path = resumed.finish().unwrap();
        assert_eq!(fs::read(path).unwrap(), data);
        assert!(!dir.path().join("photo.bin.part").exists());
        assert!(!dir.path().join("photo.bin.part.meta").exists());
    }

    #[test]
    fn receiver_discards_untagged_partial_when_sender_starts_at_zero() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("photo.bin.part"), b"stale").unwrap();
        let sender = sender(b"0123456789");
        let mut receiver =
            FileTransferReceiver::start(&sender.header(0).unwrap(), dir.path()).unwrap();
        assert_eq!(receiver.received(), 0);
        while let Some(chunk) = sender.chunk_at(receiver.received()) {
            receiver.on_chunk(&chunk).unwrap();
        }
        assert!(receiver.on_hash(&sender.hash_at(10).unwrap()));
        let path = receiver.finish().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"0123456789");
    }

    #[test]
    fn receiver_rejects_out_of_order_chunks_and_missing_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let sender = sender(b"abcdefgh");
        let header = sender.header(4).unwrap();
        // No partial prefix on disk: resume start fails closed.
        assert!(FileTransferReceiver::start(&header, dir.path()).is_err());

        let header = sender.header(0).unwrap();
        let mut receiver = FileTransferReceiver::start(&header, dir.path()).unwrap();
        let wrong_offset = FileChunk {
            transfer_id: 7,
            offset: 4,
            data: b"efgh".to_vec(),
        };
        assert!(receiver.on_chunk(&wrong_offset).is_err());
        let wrong_id = FileChunk {
            transfer_id: 8,
            offset: 0,
            data: b"abcd".to_vec(),
        };
        assert!(receiver.on_chunk(&wrong_id).is_err());
    }

    #[test]
    fn tampered_file_never_reaches_final_path_and_partial_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"abcdefgh";
        let sender = sender(data);
        let mut header = sender.header(0).unwrap();
        header.sha256 = file_sha256(b"different");
        let mut receiver = FileTransferReceiver::start(&header, dir.path()).unwrap();
        let mut offset = 0;
        while let Some(chunk) = sender.chunk_at(offset) {
            receiver.on_chunk(&chunk).unwrap();
            offset += chunk.data.len() as u64;
        }
        // Sender's own prefix hash still matches the received bytes...
        assert!(receiver.on_hash(&sender.hash_at(offset).unwrap()));
        // ...but final whole-file verification fails and removes the partial.
        assert!(receiver.finish().is_err());
        assert!(!dir.path().join("photo.bin").exists());
        assert!(!dir.path().join("photo.bin.part").exists());
    }

    #[test]
    fn receiver_abort_deletes_partial() {
        let dir = tempfile::tempdir().unwrap();
        let sender = sender(b"abcdefgh");
        let header = sender.header(0).unwrap();
        let mut receiver = FileTransferReceiver::start(&header, dir.path()).unwrap();
        receiver.on_chunk(&sender.chunk_at(0).unwrap()).unwrap();
        receiver.abort();
        assert!(!dir.path().join("photo.bin.part").exists());
        assert!(!dir.path().join("photo.bin").exists());
    }
}
