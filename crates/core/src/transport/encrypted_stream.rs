use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::kdf::derive_session_keys;
use crate::crypto::kex::compute_shared_secret;
use crate::error::{ProtocolError, TransportError};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame_codec::FrameDecoder;
use crate::transport::common::{decrypt_video_frame, send_control_frame, PUBKEY_LEN};
use crate::transport::key_state::KeyState;
use crate::transport::VideoFrameData;

/// Video frame reader — reads encrypted H.264 frames from the Android device.
pub struct VideoReader {
    read_half: OwnedReadHalf,
    frame_decoder: FrameDecoder,
    key_state: Arc<Mutex<KeyState>>,
    replay_guard: crate::protocol::replay_guard::ReplayGuard,
}

impl VideoReader {
    pub async fn read_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        loop {
            if let Some(frame) = self
                .frame_decoder
                .try_decode()
                .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?
            {
                let (epoch, rx_key) = {
                    let ks = self.key_state.lock().await;
                    (ks.epoch, ks.rx_keys.current.clone())
                };
                return decrypt_video_frame(&frame, &rx_key, epoch, &mut self.replay_guard);
            }

            let mut chunk = [0u8; 8192];
            let n = tokio::time::timeout(std::time::Duration::from_secs(10), self.read_half.read(&mut chunk))
                .await
                .map_err(|_| TransportError::Connection("video read timeout (10s)".into()))?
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
    key_state: Arc<Mutex<KeyState>>,
    seq: AtomicU64,
}

impl ControlWriter {
    pub async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.send_control_inner(event).await?;
        let should_rekey = {
            let ks = self.key_state.lock().await;
            ks.rekeying
        };
        if should_rekey {
            self.do_rekey().await?;
        }
        Ok(())
    }

    async fn send_control_inner(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut writer = self.write_half.lock().await;
        send_control_frame(&mut *writer, event, &self.key_state, seq).await
    }

    async fn do_rekey(&self) -> Result<(), TransportError> {
        let rekey_event = {
            let mut ks = self.key_state.lock().await;
            ks.prepare_rekey().map_err(TransportError::Crypto)?
        };
        let new_epoch = match &rekey_event {
            ControlEvent::Rekey(r) => r.new_epoch,
            _ => unreachable!(),
        };
        self.send_control_inner(&rekey_event).await?;
        self.key_state
            .lock()
            .await
            .install_rekey(new_epoch)
            .map_err(TransportError::Crypto)?;
        Ok(())
    }
}

pub struct EncryptedStreamTransport {
    pub reader: Mutex<VideoReader>,
    pub writer: Arc<ControlWriter>,
    pub sas: String,
    pub connected: bool,
}

impl EncryptedStreamTransport {
    pub async fn connect(port: u16, _session_id: &str) -> Result<Self, TransportError> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(TransportError::Io)?;

        let local_kp = crate::crypto::keystore::IdentityStore::new()
            .map_err(|_| TransportError::Connection("failed to open keychain".into()))?
            .load_or_generate()
            .map_err(|_| TransportError::Connection("failed to load identity key".into()))?;
        let local_pub = local_kp.public().as_bytes().to_vec();

        stream
            .write_all(&(PUBKEY_LEN as u32).to_le_bytes())
            .await
            .map_err(TransportError::Io)?;
        stream
            .write_all(&local_pub[..])
            .await
            .map_err(TransportError::Io)?;
        stream.flush().await.map_err(TransportError::Io)?;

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

        let remote_pubkey = crate::crypto::keypair::PublicKey::from_slice(&peer_pub)
            .map_err(TransportError::Crypto)?;
        let shared =
            compute_shared_secret(local_kp.private(), &remote_pubkey).map_err(TransportError::Crypto)?;
        let (d2s, s2d) = derive_session_keys(&shared).map_err(TransportError::Crypto)?;

        let local_pubkey = local_kp.public();
        let combined_fp = compute_combined_fingerprint(&local_pubkey, &remote_pubkey);
        let sas = fingerprint_to_sas_string(&combined_fp);
        tracing::info!(sas, "[encrypted] handshake complete");

        let (read_half, write_half) = stream.into_split();

        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(shared, d2s, s2d).map_err(TransportError::Crypto)?,
        ));

        let reader = VideoReader {
            read_half,
            frame_decoder: FrameDecoder::new(),
            key_state: key_state.clone(),
            replay_guard: crate::protocol::replay_guard::ReplayGuard::new(),
        };

        let writer = Arc::new(ControlWriter {
            write_half: Arc::new(Mutex::new(write_half)),
            key_state,
            seq: AtomicU64::new(1),
        });

        Ok(Self {
            reader: Mutex::new(reader),
            writer,
            sas,
            connected: true,
        })
    }

    pub fn sas(&self) -> &str {
        &self.sas
    }
}

#[async_trait::async_trait]
impl crate::transport::Transport for EncryptedStreamTransport {
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        let mut reader = self.reader.lock().await;
        reader.read_frame().await
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.writer.send_control(event).await
    }

    async fn handshake(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    async fn heartbeat(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn disconnect(&mut self) {
        self.connected = false;
    }
}

pub async fn connect_and_split(
    port: u16,
    session_id: &str,
) -> Result<(VideoReader, Arc<ControlWriter>, String), TransportError> {
    let t = EncryptedStreamTransport::connect(port, session_id).await?;
    let r = t.reader.into_inner();
    Ok((r, t.writer, t.sas))
}
