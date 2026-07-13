use bytes::{Buf, BytesMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::kdf::{derive_session_keys, EncryptionKey};
use crate::crypto::kex::compute_shared_secret;
use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::error::{CryptoError, TransportError};
use crate::protocol::control::ControlEvent;
use crate::transport::{Transport, VideoFrameData};

const HEADER_SIZE: usize = 29;
const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;
const VIDEO_STREAM_ID: u32 = 1;
const CONTROL_STREAM_ID: u32 = 2;
const PUBKEY_LEN: usize = 32;
const CONTROL_AAD: &[u8] = b"openmirror-control";

#[derive(Debug)]
pub struct EncryptedVideoError(pub String);

impl From<std::io::Error> for EncryptedVideoError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

impl From<CryptoError> for EncryptedVideoError {
    fn from(e: CryptoError) -> Self {
        Self(e.to_string())
    }
}

impl std::fmt::Display for EncryptedVideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "encrypted video: {}", self.0)
    }
}

impl std::error::Error for EncryptedVideoError {}

/// Video frame reader — reads encrypted H.264 frames from the Android device.
pub struct VideoReader {
    read_half: OwnedReadHalf,
    buf: BytesMut,
    rx_key: EncryptionKey,
    last_seq: u64,
}

impl VideoReader {
    pub async fn read_frame(
        &mut self,
    ) -> Result<(u64, u64, u32, u32, bool, Vec<u8>), EncryptedVideoError> {
        loop {
            if self.buf.len() >= HEADER_SIZE {
                let total_len = (&self.buf[..4]).get_u32_le() as usize;
                if total_len > MAX_FRAME_SIZE {
                    return Err(EncryptedVideoError(format!("frame too large: {total_len}")));
                }
                if self.buf.len() >= total_len {
                    let seq = (&self.buf[4..8]).get_u32_le() as u64;

                    // ponytail: inline replay check — ReplayProtection struct exists in
                    // crypto/replay_protection.rs but not used here. This works correctly;
                    // switch to the shared struct if adding more transport paths.
                    if seq <= self.last_seq && self.last_seq != 0 {
                        let last = self.last_seq;
                        return Err(EncryptedVideoError(format!(
                            "replay detected: seq {seq} <= last {last}"
                        )));
                    }
                    self.last_seq = seq;
                    let timestamp_us = (&self.buf[8..16]).get_u64_le();
                    let width = (&self.buf[16..20]).get_u32_le();
                    let height = (&self.buf[20..24]).get_u32_le();
                    let is_keyframe = self.buf[24] != 0;
                    let nal_len = (&self.buf[25..29]).get_u32_le() as usize;

                    let data_end = HEADER_SIZE + nal_len;
                    if data_end > total_len {
                        return Err(EncryptedVideoError("NAL data exceeds frame".into()));
                    }

                    let wire_data = self.buf[HEADER_SIZE..data_end].to_vec();
                    self.buf.advance(total_len);

                    // ponytail: reject plaintext — encryption is mandatory per AGENTS.md non-negotiables
                    if self.rx_key.as_bytes() == [0u8; 32] {
                        return Err(EncryptedVideoError("encryption key not established".into()));
                    }

                    let decrypted = if wire_data.len() > 16 {
                        let tag_start = wire_data.len() - 16;
                        let data = wire_data[..tag_start].to_vec();
                        let tag: [u8; 16] = wire_data[tag_start..]
                            .try_into()
                            .map_err(|_| EncryptedVideoError("invalid tag".into()))?;

                        let ciphertext = Ciphertext { data, tag };
                        let nonce = Nonce::from_seq_and_stream(seq, VIDEO_STREAM_ID);
                        decrypt(&self.rx_key, &nonce, b"openmirror-video", &ciphertext)
                            .map_err(|e| EncryptedVideoError(format!("decrypt: {e}")))?
                    } else {
                        return Err(EncryptedVideoError("frame too small for encryption".into()));
                    };

                    return Ok((seq, timestamp_us, width, height, is_keyframe, decrypted));
                }
            }

            let mut chunk = [0u8; 8192];
            let n = self.read_half.read(&mut chunk).await?;
            if n == 0 {
                return Err(EncryptedVideoError("connection closed".into()));
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

/// Control event writer — sends encrypted touch/key/scroll events to the Android device.
pub struct ControlWriter {
    write_half: Arc<Mutex<OwnedWriteHalf>>,
    tx_key: EncryptionKey,
    seq: AtomicU64,
}

impl ControlWriter {
    pub async fn send_control(&self, event: &ControlEvent) -> Result<(), EncryptedVideoError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);

        // Serialize the control event
        let plaintext = bincode::serialize(event)
            .map_err(|e| EncryptedVideoError(format!("serialize: {e}")))?;

        // Encrypt with ChaCha20-Poly1305
        let nonce = Nonce::from_seq_and_stream(seq, CONTROL_STREAM_ID);
        let ciphertext = encrypt(&self.tx_key, &nonce, CONTROL_AAD, &plaintext)
            .map_err(|e| EncryptedVideoError(format!("encrypt: {e}")))?;

        // Wire format: [4B LE total_len][4B LE frame_type=0x03][8B LE seq][4B LE stream_id]
        //              [4B LE ciphertext.len()][ciphertext][16B tag]
        let frame_type: u32 = 0x03; // ControlEvent
        let stream_id: u32 = CONTROL_STREAM_ID;
        let data_len = ciphertext.data.len() as u32;

        let total_len = 4 + 4 + 8 + 4 + 4 + ciphertext.data.len() + 16;
        let mut buf = Vec::with_capacity(4 + total_len);
        buf.extend_from_slice(&(total_len as u32).to_le_bytes());
        buf.extend_from_slice(&frame_type.to_le_bytes());
        buf.extend_from_slice(&seq.to_le_bytes());
        buf.extend_from_slice(&stream_id.to_le_bytes());
        buf.extend_from_slice(&data_len.to_le_bytes());
        buf.extend_from_slice(&ciphertext.data);
        buf.extend_from_slice(&ciphertext.tag);

        let mut writer = self.write_half.lock().await;
        writer
            .write_all(&buf)
            .await
            .map_err(|e| EncryptedVideoError(format!("write: {e}")))?;
        writer
            .flush()
            .await
            .map_err(|e| EncryptedVideoError(format!("flush: {e}")))
    }
}

/// Perform the ECDH handshake and split the TCP stream into reader + writer.
/// Returns (VideoReader, ControlWriter, SAS fingerprint string).
pub async fn connect_and_split(
    port: u16,
    _session_id: &str,
) -> Result<(VideoReader, Arc<ControlWriter>, String), EncryptedVideoError> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;

    let local_kp = KeyPair::generate();
    let local_pub = local_kp.public().as_bytes().to_vec();

    // Send: [4B LE len=32][32B pubkey]
    stream.write_all(&(PUBKEY_LEN as u32).to_le_bytes()).await?;
    stream.write_all(&local_pub[..]).await?;
    stream.flush().await?;

    // Read: [4B LE len=32][32B pubkey]
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let peer_len = u32::from_le_bytes(len_buf) as usize;
    if peer_len != PUBKEY_LEN {
        return Err(EncryptedVideoError(format!(
            "unexpected pubkey len: {peer_len}"
        )));
    }
    let mut peer_pub = [0u8; PUBKEY_LEN];
    stream.read_exact(&mut peer_pub).await?;

    // Derive session keys via ECDH + HKDF
    let remote_pubkey = PublicKey::from_slice(&peer_pub)?;
    let shared = compute_shared_secret(local_kp.private(), &remote_pubkey)?;
    let (d2s, s2d) = derive_session_keys(&shared)?;

    // Compute SAS fingerprint (order-independent via lexicographic sort)
    let local_pubkey = local_kp.public();
    let combined_fp = compute_combined_fingerprint(&local_pubkey, &remote_pubkey);
    let sas = fingerprint_to_sas_string(&combined_fp);
    tracing::info!(sas, "[encrypted] handshake complete");

    let (read_half, write_half) = stream.into_split();

    let reader = VideoReader {
        read_half,
        buf: BytesMut::with_capacity(8192),
        rx_key: s2d,
        last_seq: 0,
    };

    let writer = Arc::new(ControlWriter {
        write_half: Arc::new(Mutex::new(write_half)),
        tx_key: d2s,
        seq: AtomicU64::new(1),
    });

    Ok((reader, writer, sas))
}

/// Combined transport wrapping VideoReader + ControlWriter.
pub struct EncryptedTransport {
    reader: VideoReader,
    writer: Arc<ControlWriter>,
    connected: bool,
}

impl EncryptedTransport {
    pub fn new(reader: VideoReader, writer: Arc<ControlWriter>) -> Self {
        Self {
            reader,
            writer,
            connected: true,
        }
    }

    pub fn sas(&self) -> &str {
        "" // SAS is returned from connect_and_split, stored externally
    }
}

#[async_trait::async_trait]
impl Transport for EncryptedTransport {
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        self.reader
            .read_frame()
            .await
            .map_err(|e| TransportError::Connection(e.to_string()))
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.writer
            .send_control(event)
            .await
            .map_err(|e| TransportError::Connection(e.to_string()))
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn disconnect(&mut self) {
        self.connected = false;
    }
}
