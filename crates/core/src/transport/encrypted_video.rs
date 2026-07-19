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
use crate::error::{CryptoError, ProtocolError, TransportError};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame::FramePayload;
use crate::protocol::frame_codec::FrameDecoder;
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::VideoFrameData;

const CONTROL_STREAM_ID: u32 = 2;
const PUBKEY_LEN: usize = 32;
const CONTROL_AAD: &[u8] = b"openmirror-control";

/// Video frame reader — reads encrypted H.264 frames from the Android device.
pub struct VideoReader {
    read_half: OwnedReadHalf,
    frame_decoder: FrameDecoder,
    rx_key: Option<EncryptionKey>,
    replay_guard: ReplayGuard,
}

impl VideoReader {
    pub async fn read_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        loop {
            // Try to decode a frame from buffered data
            if let Some(frame) = self
                .frame_decoder
                .try_decode()
                .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?
            {
                let seq = frame.seq;
                let stream_id = frame.stream_id;

                if !self.replay_guard.check(seq, stream_id) {
                    let last = self.replay_guard.last_seq(stream_id);
                    return Err(TransportError::Crypto(CryptoError::ReplayDetected(
                        format!("seq {seq} <= last {last} on stream {stream_id}"),
                    )));
                }

                let rx_key = self.rx_key.as_ref().ok_or_else(|| {
                    TransportError::Connection("encryption key not established".into())
                })?;

                // Extract video data from Frame
                let video = match frame.payload {
                    FramePayload::Video(v) => v,
                    _ => return Err(TransportError::Connection("expected video frame".into())),
                };

                // Decrypt the NAL data
                let ciphertext = Ciphertext {
                    data: video.data.data,
                    tag: video.data.tag,
                };
                let nonce = Nonce::from_seq_and_stream(seq, 1); // video stream_id = 1
                let decrypted = decrypt(rx_key, &nonce, b"openmirror-video", &ciphertext)
                    .map_err(TransportError::Crypto)?;

                return Ok((
                    seq,
                    video.timestamp_us,
                    video.width,
                    video.height,
                    video.is_keyframe,
                    decrypted,
                ));
            }

            // Need more data
            let mut chunk = [0u8; 8192];
            let n = self
                .read_half
                .read(&mut chunk)
                .await
                .map_err(TransportError::Io)?;
            if n == 0 {
                return Err(TransportError::Connection("connection closed".into()));
            }
            self.frame_decoder.feed(&chunk[..n]);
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
    pub async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);

        // Serialize the control event
        let plaintext = bincode::serialize(event)
            .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;

        // Encrypt with ChaCha20-Poly1305
        let nonce = Nonce::from_seq_and_stream(seq, CONTROL_STREAM_ID);
        let ciphertext =
            encrypt(&self.tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;

        // ponytail: USB uses custom wire format to match server APK's SocketServer.kt
        // which expects: [4B total_len][4B frame_type=0x03][8B seq][4B stream_id][4B ciphertext_len][ciphertext][16B tag]
        // This differs from QUIC which uses the bincode frame codec.
        // Unification requires changing both Rust and Kotlin sides together.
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
            .map_err(TransportError::Io)?;
        writer.flush().await.map_err(TransportError::Io)
    }
}

/// Perform the ECDH handshake and split the TCP stream into reader + writer.
/// Returns (VideoReader, ControlWriter, SAS fingerprint string).
pub async fn connect_and_split(
    port: u16,
    _session_id: &str,
) -> Result<(VideoReader, Arc<ControlWriter>, String), TransportError> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(TransportError::Io)?;

    let local_kp = KeyPair::generate();
    let local_pub = local_kp.public().as_bytes().to_vec();

    // Send: [4B LE len=32][32B pubkey]
    stream
        .write_all(&(PUBKEY_LEN as u32).to_le_bytes())
        .await
        .map_err(TransportError::Io)?;
    stream
        .write_all(&local_pub[..])
        .await
        .map_err(TransportError::Io)?;
    stream.flush().await.map_err(TransportError::Io)?;

    // Read: [4B LE len=32][32B pubkey]
    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .await
        .map_err(TransportError::Io)?;
    let peer_len = u32::from_le_bytes(len_buf) as usize;
    if peer_len != PUBKEY_LEN {
        return Err(TransportError::Protocol(
            ProtocolError::InvalidFrame(format!("unexpected pubkey len: {peer_len}")),
        ));
    }
    let mut peer_pub = [0u8; PUBKEY_LEN];
    stream
        .read_exact(&mut peer_pub)
        .await
        .map_err(TransportError::Io)?;

    // Derive session keys via ECDH + HKDF
    let remote_pubkey = PublicKey::from_slice(&peer_pub).map_err(TransportError::Crypto)?;
    let shared =
        compute_shared_secret(local_kp.private(), &remote_pubkey).map_err(TransportError::Crypto)?;
    let (d2s, s2d) = derive_session_keys(&shared).map_err(TransportError::Crypto)?;

    // Compute SAS fingerprint (order-independent via lexicographic sort)
    let local_pubkey = local_kp.public();
    let combined_fp = compute_combined_fingerprint(&local_pubkey, &remote_pubkey);
    let sas = fingerprint_to_sas_string(&combined_fp);
    tracing::info!(sas, "[encrypted] handshake complete");

    let (read_half, write_half) = stream.into_split();

    let reader = VideoReader {
        read_half,
        frame_decoder: FrameDecoder::new(),
        rx_key: Some(s2d),
        replay_guard: ReplayGuard::new(),
    };

    let writer = Arc::new(ControlWriter {
        write_half: Arc::new(Mutex::new(write_half)),
        tx_key: d2s,
        seq: AtomicU64::new(1),
    });

    Ok((reader, writer, sas))
}
