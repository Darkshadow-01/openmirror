// Phase 2b QUIC transport (quinn + rustls) for LAN mirroring.
//
// Wire contract matches the Phase 2e Android `kwik` runtime
// (`docs/PHASE_2_LAN_PROTOCOL.md` §3.2): ALPN `openmirror/2`, stream 0 raw
// X25519 key exchange + capability negotiation, then one peer-initiated
// bidirectional QUIC stream per data channel preceded by its channel byte.
// Payloads stay sealed with the existing X25519/HKDF/ChaCha20-Poly1305 stack
// (per-channel AAD `openmirror-lan-v1:<channel>`), so there is no plaintext
// data mode. QUIC's TLS layer is hop encryption only; peer identity comes from
// the app-layer TOFU/SAS handshake (self-signed certs are accepted because the
// certificate is not the identity).

pub mod framing;
pub mod handshake;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use quinn::{Connection, Endpoint, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Mutex, Notify};
use tokio::time::timeout;

use crate::crypto::keypair::{KeyPair, PublicKey};
use crate::discovery::qr_pairing::{
    now_ms, pairing_ack_payload, pairing_ack_valid, QrPairingMode, QrPairingProof,
};
use crate::error::{ProtocolError, TransportError};
use crate::protocol::continuity::{
    negotiate_capabilities, AbrFeedback, AudioFrame, CapabilityNegotiation, FileChunk,
    FileHashHeader, FileResume, FileTransferHeader, HandoffAck, Heartbeat, NotificationMessage,
    QuickReply, VideoCapabilities, VideoSettings, ABR_MAX_BITRATE_KBPS, ABR_MIN_BITRATE_KBPS,
    CAPABILITY_AUDIO, CAPABILITY_CLIPBOARD, CAPABILITY_CONTROL, CAPABILITY_FILE_TRANSFER,
    CAPABILITY_NOTIFICATIONS, CAPABILITY_VIDEO, FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_AUDIO,
    FRAME_TYPE_CAPABILITY_NEGOTIATION, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH,
    FRAME_TYPE_FILE_RESUME, FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HANDOFF_ACK,
    FRAME_TYPE_HEARTBEAT, FRAME_TYPE_NOTIFICATION, FRAME_TYPE_NOTIFICATION_REPLY,
    FRAME_TYPE_PAIRING_ACK, FRAME_TYPE_PAIRING_PROOF, FRAME_TYPE_VIDEO_CAPABILITIES,
    FRAME_TYPE_VIDEO_SETTINGS, KNOWN_CAPABILITIES, PROTOCOL_VERSION, STREAM_ID_AUDIO,
    STREAM_ID_CLIPBOARD, STREAM_ID_FILE_TRANSFER, STREAM_ID_HANDSHAKE, STREAM_ID_INPUT_CONTROL,
    STREAM_ID_NOTIFICATIONS, STREAM_ID_VIDEO,
};
use crate::protocol::control::{validate_clipboard_text, ClipboardEvent, ControlEvent};
use crate::protocol::frame::FrameType;
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::{BitrateHint, Transport, VideoFrameData};
use framing::{open_frame, seal_frame, EnvelopeDecoder, PlainFrameDecoder, MAX_ENVELOPE_BYTES};
use handshake::{
    derive_keys, read_capability_frame, read_plain_frame, read_pubkey_frame, sas_for,
    verify_peer_identity, write_capability_frame, write_plain_frame, write_pubkey_frame,
    HandshakeState, QuicKeys, PUBKEY_BYTES,
};

const ALPN: &[u8] = b"openmirror/2";
const SERVER_NAME: &str = "openmirror.local";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CHANNEL_WAIT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const KEEP_ALIVE: Duration = Duration::from_secs(5);
const INBOUND_QUEUE: usize = 64;
const READ_CHUNK: usize = 64 * 1024;

/// Connection parameters for one LAN session.
#[derive(Clone)]
pub struct QuicConfig {
    /// Static X25519 identity (OS keychain on desktop). Never logged.
    pub identity: KeyPair,
    /// Trusted peer identity for silent reconnect; `None` = first pairing.
    pub expected_peer: Option<[u8; PUBKEY_BYTES]>,
    /// Local capability mask (validated against known bits).
    pub capabilities: u32,
    /// Display name announced in the handshake (1..=64 displayable bytes).
    pub display_name: String,
    /// Optional QR pairing mode. Client role verifies the device's proof;
    /// server role issues the proof and waits for the ack. `None` keeps the
    /// existing SAS/TOFU handshake unchanged.
    pub pairing: Option<Arc<StdMutex<QrPairingMode>>>,
}

impl QuicConfig {
    pub fn new(identity: KeyPair, display_name: impl Into<String>) -> Self {
        Self {
            identity,
            expected_peer: None,
            capabilities: KNOWN_CAPABILITIES,
            display_name: display_name.into(),
            pairing: None,
        }
    }
}

/// Decrypted message received on a logical stream. Handshake-stream frames
/// (heartbeat / handoff ack / capability negotiation) use `stream_id = 0`
/// and `seq = 0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingFrame {
    pub stream_id: u32,
    pub frame_type: u32,
    pub seq: u64,
    pub payload: Vec<u8>,
}

/// Video codec ids carried in `QuicVideoFrame::codec` (append-only).
pub use crate::protocol::continuity::{VIDEO_CODEC_H264, VIDEO_CODEC_H265};
/// Fixed bincode header bytes before `data`: seq, timestamp_us, codec,
/// is_keyframe, width, height and data length.
pub const LAN_VIDEO_FIXED_BYTES: usize = 34;
/// Largest encrypted video payload that still fits the 4 MiB LAN envelope
/// (24 B envelope header + 16 B AEAD tag overhead).
pub const LAN_VIDEO_MAX_PAYLOAD_BYTES: usize = MAX_ENVELOPE_BYTES - 40;
/// Largest `data` NAL payload in one video frame.
pub const LAN_VIDEO_MAX_DATA_BYTES: usize = LAN_VIDEO_MAX_PAYLOAD_BYTES - LAN_VIDEO_FIXED_BYTES;

/// Video payload for a QUIC video stream frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuicVideoFrame {
    pub seq: u64,
    pub timestamp_us: u64,
    pub codec: u8,
    pub is_keyframe: bool,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl QuicVideoFrame {
    /// Fail-closed field and size validation shared by encode and decode.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.codec != VIDEO_CODEC_H264 && self.codec != VIDEO_CODEC_H265 {
            return Err(ProtocolError::InvalidFrame(
                "unsupported LAN video codec".into(),
            ));
        }
        if self.width == 0 || self.height == 0 {
            return Err(ProtocolError::InvalidFrame(
                "LAN video dimensions must be non-zero".into(),
            ));
        }
        if self.data.is_empty() || self.data.len() > LAN_VIDEO_MAX_DATA_BYTES {
            return Err(ProtocolError::InvalidFrame(
                "LAN video data length out of bounds".into(),
            ));
        }
        Ok(())
    }

    /// Encode the byte-exact Android `LanVideo.kt` bincode layout.
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let mut out = Vec::with_capacity(LAN_VIDEO_FIXED_BYTES + self.data.len());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.timestamp_us.to_le_bytes());
        out.push(self.codec);
        out.push(u8::from(self.is_keyframe));
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&(self.data.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.data);
        Ok(out)
    }

    /// Strictly decode one payload without trusting length prefixes before
    /// bounds checks; rejects truncation, trailing bytes and invalid fields.
    pub fn decode(payload: &[u8]) -> Result<Self, ProtocolError> {
        if payload.len() < LAN_VIDEO_FIXED_BYTES + 1 {
            return Err(ProtocolError::InvalidFrame(
                "truncated LAN video payload".into(),
            ));
        }
        if payload.len() > LAN_VIDEO_MAX_PAYLOAD_BYTES {
            return Err(ProtocolError::FrameTooLarge(payload.len()));
        }
        let mut cursor = 0usize;
        let read_u64 = |cursor: &mut usize| -> u64 {
            let value = u64::from_le_bytes(payload[*cursor..*cursor + 8].try_into().unwrap());
            *cursor += 8;
            value
        };
        let seq = read_u64(&mut cursor);
        let timestamp_us = read_u64(&mut cursor);
        let codec = payload[cursor];
        cursor += 1;
        let is_keyframe = match payload[cursor] {
            0 => false,
            1 => true,
            _ => {
                return Err(ProtocolError::InvalidFrame(
                    "invalid LAN video keyframe flag".into(),
                ))
            }
        };
        cursor += 1;
        let width = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let height = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let data_len = read_u64(&mut cursor);
        if data_len == 0 || data_len > LAN_VIDEO_MAX_DATA_BYTES as u64 {
            return Err(ProtocolError::InvalidFrame(
                "LAN video data length out of bounds".into(),
            ));
        }
        if data_len != (payload.len() - LAN_VIDEO_FIXED_BYTES) as u64 {
            return Err(ProtocolError::InvalidFrame(
                "LAN video data length mismatch".into(),
            ));
        }
        let video = Self {
            seq,
            timestamp_us,
            codec,
            is_keyframe,
            width,
            height,
            data: payload[LAN_VIDEO_FIXED_BYTES..].to_vec(),
        };
        video.validate()?;
        Ok(video)
    }
}

/// RFC 9218-style stream urgency: lower is sent first. Control/input are
/// immediate, media is real-time, clipboard/notifications normal, files
/// background (Blueprint §3).
pub const fn stream_priority(stream_id: u32) -> i32 {
    match stream_id {
        STREAM_ID_HANDSHAKE | STREAM_ID_INPUT_CONTROL => 0,
        STREAM_ID_VIDEO => 1,
        STREAM_ID_AUDIO => 2,
        STREAM_ID_CLIPBOARD | STREAM_ID_NOTIFICATIONS => 4,
        _ => 6,
    }
}

fn capability_for_channel(channel: u32) -> Option<u32> {
    match channel {
        STREAM_ID_VIDEO => Some(CAPABILITY_VIDEO),
        STREAM_ID_AUDIO => Some(CAPABILITY_AUDIO),
        STREAM_ID_INPUT_CONTROL => Some(CAPABILITY_CONTROL),
        STREAM_ID_CLIPBOARD => Some(CAPABILITY_CLIPBOARD),
        STREAM_ID_NOTIFICATIONS => Some(CAPABILITY_NOTIFICATIONS),
        STREAM_ID_FILE_TRANSFER => Some(CAPABILITY_FILE_TRANSFER),
        _ => None,
    }
}

const DATA_CHANNELS: [u32; 6] = [
    STREAM_ID_INPUT_CONTROL,
    STREAM_ID_VIDEO,
    STREAM_ID_AUDIO,
    STREAM_ID_CLIPBOARD,
    STREAM_ID_NOTIFICATIONS,
    STREAM_ID_FILE_TRANSFER,
];

fn hint_kbps(max_bitrate_bps: u32) -> u32 {
    (max_bitrate_bps / 1000).clamp(ABR_MIN_BITRATE_KBPS, ABR_MAX_BITRATE_KBPS)
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

fn connection_error(context: &str, error: impl std::fmt::Display) -> TransportError {
    TransportError::Connection(format!("{context}: {error}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Client,
    Server,
}

/// Per-channel sender: the sequence counter lives under the same lock as the
/// write so concurrent sends cannot reorder sequence numbers on the wire.
struct ChannelSender {
    stream: SendStream,
    next_seq: u64,
}

type ChannelHandle = Arc<Mutex<ChannelSender>>;

struct Channels {
    map: Mutex<HashMap<u32, ChannelHandle>>,
    notify: Notify,
}

impl Channels {
    fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            notify: Notify::new(),
        }
    }

    async fn get(&self, channel: u32) -> Option<ChannelHandle> {
        self.map.lock().await.get(&channel).cloned()
    }

    async fn insert(&self, channel: u32, sender: ChannelHandle) -> bool {
        let inserted = {
            let mut map = self.map.lock().await;
            if let std::collections::hash_map::Entry::Vacant(entry) = map.entry(channel) {
                entry.insert(sender);
                true
            } else {
                false
            }
        };
        if inserted {
            self.notify.notify_one();
        }
        inserted
    }

    async fn wait(&self, channel: u32, wait: Duration) -> Option<ChannelHandle> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if let Some(sender) = self.get(channel).await {
                return Some(sender);
            }
            if tokio::time::timeout_at(deadline, self.notify.notified())
                .await
                .is_err()
            {
                return None;
            }
        }
    }
}

pub struct QuicTransport {
    conn: Connection,
    // Keeps the endpoint driver alive for as long as this transport is used.
    _endpoint: Endpoint,
    role: Role,
    keys: Arc<QuicKeys>,
    peer_identity: [u8; PUBKEY_BYTES],
    sas: String,
    capabilities: u32,
    /// Set once the peer is trusted (known key reconnect or SAS confirm).
    authorized: Arc<AtomicBool>,
    inbound: mpsc::Receiver<IncomingFrame>,
    inbound_tx: mpsc::Sender<IncomingFrame>,
    handshake_tx: Arc<Mutex<SendStream>>,
    channels: Arc<Channels>,
    open_lock: Mutex<()>,
    replay_guard: Arc<Mutex<ReplayGuard>>,
    heartbeat_seq: AtomicU64,
    connected: bool,
}

impl QuicTransport {
    /// Peer's X25519 identity from the handshake (TOFU key to persist after
    /// pairing).
    pub fn peer_identity(&self) -> [u8; PUBKEY_BYTES] {
        self.peer_identity
    }

    /// 6-word SAS to show the user on first pairing.
    pub fn sas(&self) -> &str {
        &self.sas
    }

    /// Capability mask both peers support.
    pub fn capabilities(&self) -> u32 {
        self.capabilities
    }

    /// True until the peer is trusted (trusted reconnect or confirmed SAS).
    pub fn is_first_pairing(&self) -> bool {
        !self.authorized.load(Ordering::Acquire)
    }

    /// Confirm the SAS for a first pairing: unlocks all negotiated data
    /// channels and opens them (client role) so the device can send back.
    pub async fn confirm_sas(&mut self) -> Result<(), TransportError> {
        if !self.authorized.load(Ordering::Acquire) {
            self.authorized.store(true, Ordering::Release);
            if self.role == Role::Client {
                if let Err(error) = self.open_all_channels().await {
                    self.authorized.store(false, Ordering::Release);
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Receive the next decrypted frame (or plaintext stream-0 frame) from
    /// any stream.
    pub async fn recv(&mut self) -> Result<IncomingFrame, TransportError> {
        let frame = if let Ok(frame) = self.inbound.try_recv() {
            frame
        } else {
            // `inbound_tx` is stored on `self`, so the channel never closes on its
            // own; watch the QUIC connection so a peer unplug fails `recv()` now
            // instead of waiting for a frame or the idle timeout.
            tokio::select! {
                frame = self.inbound.recv() => {
                    frame.ok_or_else(|| TransportError::Connection("QUIC connection closed".into()))?
                }
                _ = self.conn.closed() => {
                    return Err(TransportError::Connection("QUIC connection closed".into()));
                }
            }
        };
        if matches!(
            frame.frame_type,
            FRAME_TYPE_PAIRING_PROOF | FRAME_TYPE_PAIRING_ACK
        ) {
            return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                "pairing frame outside pairing mode".into(),
            )));
        }
        Ok(frame)
    }

    async fn ensure_channel(&self, channel: u32) -> Result<ChannelHandle, TransportError> {
        let capability = capability_for_channel(channel).ok_or_else(|| {
            TransportError::Protocol(ProtocolError::InvalidFrame(format!(
                "invalid LAN channel {channel}"
            )))
        })?;
        if self.capabilities & capability == 0 {
            return Err(TransportError::Connection(format!(
                "capability {capability:#x} was not negotiated"
            )));
        }
        if !self.authorized.load(Ordering::Acquire) {
            return Err(TransportError::Connection(
                "peer is not trusted until the SAS is confirmed".into(),
            ));
        }
        if self.role == Role::Client {
            if let Some(sender) = self.channels.get(channel).await {
                return Ok(sender);
            }
            let _guard = self.open_lock.lock().await;
            if let Some(sender) = self.channels.get(channel).await {
                return Ok(sender);
            }
            let (mut send, recv) = self
                .conn
                .open_bi()
                .await
                .map_err(|e| connection_error("QUIC open_bi failed", e))?;
            send.set_priority(stream_priority(channel))
                .map_err(|e| connection_error("QUIC set_priority failed", e))?;
            // Phase 2e contract: every peer-initiated stream starts with its
            // channel byte before any frames.
            send.write_all(&[channel as u8])
                .await
                .map_err(|e| connection_error("QUIC channel byte write failed", e))?;
            let sender = Arc::new(Mutex::new(ChannelSender {
                stream: send,
                next_seq: 0,
            }));
            if !self.channels.insert(channel, sender.clone()).await {
                return Err(TransportError::Connection(format!(
                    "duplicate LAN channel {channel}"
                )));
            }
            spawn_data_reader(
                recv,
                channel,
                self.keys.clone(),
                self.replay_guard.clone(),
                self.inbound_tx.clone(),
            );
            Ok(sender)
        } else {
            self.channels
                .wait(channel, CHANNEL_WAIT)
                .await
                .ok_or_else(|| {
                    TransportError::Connection(format!("peer did not open LAN channel {channel}"))
                })
        }
    }

    async fn open_all_channels(&self) -> Result<(), TransportError> {
        for channel in DATA_CHANNELS {
            let capability = capability_for_channel(channel).expect("data channel has capability");
            if self.capabilities & capability != 0 {
                self.ensure_channel(channel).await?;
            }
        }
        Ok(())
    }

    async fn send_frame(
        &self,
        frame_type: u32,
        channel: u32,
        payload: &[u8],
    ) -> Result<(), TransportError> {
        let sender = self.ensure_channel(channel).await?;
        let mut sender = sender.lock().await;
        let seq = sender.next_seq;
        sender.next_seq += 1;
        let frame = seal_frame(frame_type, seq, channel, &self.keys.tx, payload)
            .map_err(TransportError::Crypto)?;
        sender
            .stream
            .write_all(&frame)
            .await
            .map_err(|e| connection_error("QUIC write failed", e))
    }

    async fn send_plain(&self, frame_type: u32, payload: &[u8]) -> Result<(), TransportError> {
        let mut send = self.handshake_tx.lock().await;
        write_plain_frame(&mut send, frame_type, payload).await
    }

    pub async fn send_video(&self, frame: &QuicVideoFrame) -> Result<(), TransportError> {
        let payload = frame.encode().map_err(TransportError::Protocol)?;
        self.send_frame(FrameType::VideoFrame as u32, STREAM_ID_VIDEO, &payload)
            .await
    }

    pub async fn send_audio(&self, frame: &AudioFrame) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_AUDIO,
            STREAM_ID_AUDIO,
            &frame.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_clipboard(&self, text: &str) -> Result<(), TransportError> {
        validate_clipboard_text(text).map_err(TransportError::Protocol)?;
        let event = ControlEvent::Clipboard(ClipboardEvent {
            text: text.to_string(),
        });
        let payload = bincode::serialize(&event)
            .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;
        self.send_frame(
            FrameType::ControlEvent as u32,
            STREAM_ID_CLIPBOARD,
            &payload,
        )
        .await
    }

    pub async fn send_notification(
        &self,
        notification: &NotificationMessage,
    ) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_NOTIFICATION,
            STREAM_ID_NOTIFICATIONS,
            &notification.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_notification_reply(&self, reply: &QuickReply) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_NOTIFICATION_REPLY,
            STREAM_ID_NOTIFICATIONS,
            &reply.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_file_header(
        &self,
        header: &FileTransferHeader,
    ) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_FILE_TRANSFER_HEADER,
            STREAM_ID_FILE_TRANSFER,
            &header.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_file_chunk(&self, chunk: &FileChunk) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_FILE_CHUNK,
            STREAM_ID_FILE_TRANSFER,
            &chunk.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_file_resume(&self, resume: &FileResume) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_FILE_RESUME,
            STREAM_ID_FILE_TRANSFER,
            &resume.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_file_hash(&self, hash: &FileHashHeader) -> Result<(), TransportError> {
        self.send_frame(
            FRAME_TYPE_FILE_HASH,
            STREAM_ID_FILE_TRANSFER,
            &hash.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    /// Advertised capabilities as a plaintext stream-0 capability frame.
    pub async fn send_capability_negotiation(
        &self,
        display_name: &str,
    ) -> Result<(), TransportError> {
        let negotiation = CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: self.capabilities,
            display_name: display_name.to_string(),
        };
        negotiation.validate().map_err(TransportError::Protocol)?;
        let payload = negotiation.encode().map_err(TransportError::Protocol)?;
        self.send_plain(FRAME_TYPE_CAPABILITY_NEGOTIATION, &payload)
            .await
    }

    pub async fn send_heartbeat(&self) -> Result<(), TransportError> {
        self.send_heartbeat_seq().await.map(|_| ())
    }

    /// Send a heartbeat and return its sequence so the caller can match the
    /// peer's `Heartbeat.reply_to` and measure RTT for ABR feedback.
    pub async fn send_heartbeat_seq(&self) -> Result<u64, TransportError> {
        let sequence = self.heartbeat_seq.fetch_add(1, Ordering::Relaxed);
        let heartbeat = Heartbeat {
            seq: sequence,
            timestamp_us: now_us(),
            reply_to: None,
        };
        self.send_plain(
            FRAME_TYPE_HEARTBEAT,
            &heartbeat.encode().map_err(TransportError::Protocol)?,
        )
        .await?;
        Ok(sequence)
    }

    /// Answer a peer heartbeat request (`reply_to = Some(peer_seq)`).
    pub async fn send_heartbeat_reply(&self, reply_to: u64) -> Result<(), TransportError> {
        let sequence = self.heartbeat_seq.fetch_add(1, Ordering::Relaxed);
        let heartbeat = Heartbeat {
            seq: sequence,
            timestamp_us: now_us(),
            reply_to: Some(reply_to),
        };
        self.send_plain(
            FRAME_TYPE_HEARTBEAT,
            &heartbeat.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    pub async fn send_abr_feedback(&self, feedback: &AbrFeedback) -> Result<(), TransportError> {
        feedback.validate().map_err(TransportError::Protocol)?;
        self.send_plain(
            FRAME_TYPE_ABR_FEEDBACK,
            &feedback.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }

    /// Advertise video codec/quality support on stream 0 during/after the handshake.
    pub async fn send_video_capabilities(
        &self,
        capabilities: &VideoCapabilities,
    ) -> Result<(), TransportError> {
        let payload = capabilities.encode().map_err(TransportError::Protocol)?;
        self.send_plain(FRAME_TYPE_VIDEO_CAPABILITIES, &payload)
            .await
    }

    /// Apply validated live video quality settings over the plaintext stream-0 path.
    pub async fn send_video_settings(
        &self,
        settings: &VideoSettings,
    ) -> Result<(), TransportError> {
        let payload = settings.encode().map_err(TransportError::Protocol)?;
        self.send_plain(FRAME_TYPE_VIDEO_SETTINGS, &payload).await
    }

    pub async fn send_handoff_ack(&self, ack: &HandoffAck) -> Result<(), TransportError> {
        self.send_plain(
            FRAME_TYPE_HANDOFF_ACK,
            &ack.encode().map_err(TransportError::Protocol)?,
        )
        .await
    }
}

#[async_trait::async_trait]
impl Transport for QuicTransport {
    /// Reads the next video frame. Non-video frames are discarded here; the
    /// runtime should use [`QuicTransport::recv`] to consume every stream.
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        loop {
            let frame = self.recv().await?;
            if frame.frame_type != FrameType::VideoFrame as u32
                || frame.stream_id != STREAM_ID_VIDEO
            {
                continue;
            }
            let video = QuicVideoFrame::decode(&frame.payload).map_err(TransportError::Protocol)?;
            return Ok((
                video.seq,
                video.timestamp_us,
                video.width,
                video.height,
                video.is_keyframe,
                video.data,
            ));
        }
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let payload = bincode::serialize(event)
            .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;
        self.send_frame(
            FrameType::ControlEvent as u32,
            STREAM_ID_INPUT_CONTROL,
            &payload,
        )
        .await
    }

    async fn send_bitrate_hint(&self, hint: BitrateHint) -> Result<(), TransportError> {
        // shortcut: hint seq shares heartbeat_seq with real ABR feedback; this
        // path is test-only until a production bitrate-hint caller exists.
        self.send_abr_feedback(&AbrFeedback {
            seq: self.heartbeat_seq.fetch_add(1, Ordering::Relaxed),
            rtt_us: 0,
            decode_p50_us: 0,
            target_bitrate_kbps: hint_kbps(hint.max_bitrate_bps),
        })
        .await
    }

    async fn handshake(&mut self) -> Result<(), TransportError> {
        // The QUIC handshake runs in `connect`/`QuicServer::accept`.
        Ok(())
    }

    async fn heartbeat(&mut self) -> Result<(), TransportError> {
        self.send_heartbeat().await
    }

    fn is_connected(&self) -> bool {
        self.connected && self.conn.close_reason().is_none()
    }

    fn disconnect(&mut self) {
        self.connected = false;
        self.conn.close(0u32.into(), b"disconnect");
    }

    fn peer_pubkey(&self) -> Option<[u8; PUBKEY_BYTES]> {
        Some(self.peer_identity)
    }
}

/// Listener side of a LAN session (the device/Android peer in production).
pub struct QuicServer {
    endpoint: Endpoint,
    identity: KeyPair,
    expected_peer: Option<[u8; PUBKEY_BYTES]>,
    capabilities: u32,
    display_name: String,
    pairing: Option<Arc<StdMutex<QrPairingMode>>>,
}

impl QuicServer {
    pub fn bind(addr: SocketAddr, config: QuicConfig) -> Result<Self, TransportError> {
        validate_config(&config)?;
        let endpoint = Endpoint::server(server_config()?, addr)
            .map_err(|e| connection_error("QUIC server bind failed", e))?;
        Ok(Self {
            endpoint,
            identity: config.identity,
            expected_peer: config.expected_peer,
            capabilities: config.capabilities,
            display_name: config.display_name,
            pairing: config.pairing,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        self.endpoint
            .local_addr()
            .map_err(|e| connection_error("QUIC local_addr failed", e))
    }

    pub async fn accept(&self) -> Result<QuicTransport, TransportError> {
        let incoming = self
            .endpoint
            .accept()
            .await
            .ok_or_else(|| TransportError::Connection("QUIC endpoint closed".into()))?;
        let conn = incoming
            .await
            .map_err(|e| connection_error("QUIC accept failed", e))?;
        timeout(
            HANDSHAKE_TIMEOUT,
            server_handshake(
                conn,
                self.endpoint.clone(),
                self.identity.clone(),
                self.expected_peer,
                self.capabilities,
                self.display_name.clone(),
                self.pairing.clone(),
            ),
        )
        .await
        .map_err(|_| TransportError::Timeout)?
    }
}

fn validate_config(config: &QuicConfig) -> Result<(), TransportError> {
    CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities: config.capabilities,
        display_name: config.display_name.clone(),
    }
    .validate()
    .map_err(TransportError::Protocol)
}

fn transport_config() -> quinn::TransportConfig {
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(Some(
        IDLE_TIMEOUT
            .try_into()
            .expect("30s idle timeout fits QUIC varint"),
    ));
    transport.keep_alive_interval(Some(KEEP_ALIVE));
    transport
}

// rustls 0.23.48 deprecated ring's provider because it lacks post-quantum
// suites. The rest of OpenMirror is ring-based (same primitives as USB), so
// the warning is accepted here; post-quantum is a protocol decision, not a
// dependency swap.
#[allow(deprecated)]
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn server_config() -> Result<quinn::ServerConfig, TransportError> {
    let certified = rcgen::generate_simple_self_signed(vec![SERVER_NAME.to_string()])
        .map_err(|e| connection_error("QUIC certificate generation failed", e))?;
    let cert = certified.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(certified.key_pair.serialize_der().into());
    let mut crypto = rustls::ServerConfig::builder_with_provider(crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| connection_error("rustls server config failed", e))?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| connection_error("rustls certificate install failed", e))?;
    crypto.alpn_protocols = vec![ALPN.to_vec()];
    let quic = quinn::crypto::rustls::QuicServerConfig::try_from(crypto)
        .map_err(|e| connection_error("QUIC server config failed", e))?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(quic));
    config.transport_config(Arc::new(transport_config()));
    Ok(config)
}

#[allow(deprecated)]
fn client_crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    // Android kwik/agent15 supports only secp256r1 key shares and has no
    // HelloRetryRequest; rustls defaults lead with P-384/X25519/P-256 and the
    // handshake fails with TLS alert 47. Restricting this client-wide is an
    // intentional compatibility tradeoff for the Android server target.
    let mut provider = rustls::crypto::ring::default_provider();
    provider.kx_groups = vec![rustls::crypto::ring::kx_group::SECP256R1];
    Arc::new(provider)
}

fn client_config() -> Result<quinn::ClientConfig, TransportError> {
    let provider = client_crypto_provider();
    let mut crypto = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| connection_error("rustls client config failed", e))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate(provider)))
        .with_no_client_auth();
    crypto.alpn_protocols = vec![ALPN.to_vec()];
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(crypto)
        .map_err(|e| connection_error("QUIC client config failed", e))?;
    let mut config = quinn::ClientConfig::new(Arc::new(quic));
    config.transport_config(Arc::new(transport_config()));
    Ok(config)
}

/// The self-signed QUIC certificate is not the peer identity; the X25519
/// TOFU/SAS handshake authenticates the peer and derives the E2E keys.
#[derive(Debug)]
struct AcceptAnyCertificate(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Connect to a LAN device and run the encrypted handshake.
pub async fn connect(
    addr: SocketAddr,
    config: QuicConfig,
) -> Result<QuicTransport, TransportError> {
    validate_config(&config)?;
    let bind: SocketAddr = if addr.is_ipv4() {
        "0.0.0.0:0".parse().unwrap()
    } else {
        "[::]:0".parse().unwrap()
    };
    let mut endpoint =
        Endpoint::client(bind).map_err(|e| connection_error("QUIC client bind failed", e))?;
    endpoint.set_default_client_config(client_config()?);
    let conn = endpoint
        .connect(addr, SERVER_NAME)
        .map_err(|e| connection_error("QUIC connect failed", e))?
        .await
        .map_err(|e| connection_error("QUIC handshake failed", e))?;
    timeout(HANDSHAKE_TIMEOUT, client_handshake(conn, endpoint, config))
        .await
        .map_err(|_| TransportError::Timeout)?
}

async fn client_handshake(
    conn: Connection,
    endpoint: Endpoint,
    config: QuicConfig,
) -> Result<QuicTransport, TransportError> {
    let (mut send, mut recv) = conn
        .open_bi()
        .await
        .map_err(|e| connection_error("QUIC open_bi failed", e))?;
    send.set_priority(stream_priority(STREAM_ID_HANDSHAKE))
        .map_err(|e| connection_error("QUIC set_priority failed", e))?;
    // Phase 2e contract: stream 0 starts with channel byte 0.
    send.write_all(&[STREAM_ID_HANDSHAKE as u8])
        .await
        .map_err(|e| connection_error("QUIC handshake channel write failed", e))?;

    let local_pubkey = config.identity.public().0;
    write_pubkey_frame(&mut send, &local_pubkey).await?;

    let peer_pubkey = read_pubkey_frame(&mut recv).await?;
    let peer_key = PublicKey::from_slice(&peer_pubkey).map_err(TransportError::Crypto)?;
    let mut first_pairing = verify_peer_identity(config.expected_peer, &peer_key)?;
    let pairing = config.pairing.clone();

    let mut state = HandshakeState::new();
    state.mark_pubkey_sent()?;
    state.mark_pubkey_received()?;
    let keys = derive_keys(&config.identity, &peer_pubkey, true)?;
    state.mark_keys_derived()?;

    let local_negotiation = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities: config.capabilities,
        display_name: config.display_name.clone(),
    };
    local_negotiation
        .validate()
        .map_err(TransportError::Protocol)?;
    write_capability_frame(&mut send, &local_negotiation).await?;
    let remote_negotiation = read_capability_frame(&mut recv).await?;
    let capabilities = negotiate_capabilities(&local_negotiation, &remote_negotiation)
        .map_err(TransportError::Protocol)?;
    state.mark_negotiated()?;

    if let Some(mode) = pairing {
        let (frame_type, payload) = read_plain_frame(&mut recv).await?;
        if frame_type != FRAME_TYPE_PAIRING_PROOF {
            return Err(TransportError::Connection(
                "expected QR pairing proof frame".into(),
            ));
        }
        let proof = QrPairingProof::decode(&payload)
            .map_err(|e| TransportError::Connection(format!("invalid QR pairing proof: {e}")))?;
        mode.lock()
            .unwrap_or_else(|e| e.into_inner())
            .verify_proof(now_ms(), &peer_key, &proof)
            .map_err(|e| TransportError::Connection(format!("QR pairing rejected: {e}")))?;
        write_plain_frame(&mut send, FRAME_TYPE_PAIRING_ACK, &pairing_ack_payload()).await?;
        first_pairing = false;
    }

    let sas = sas_for(&config.identity.public(), &peer_key);
    let transport = build_transport(BuildArgs {
        conn,
        endpoint,
        role: Role::Client,
        keys,
        peer_identity: peer_pubkey,
        sas,
        capabilities,
        first_pairing,
        handshake_send: send,
        handshake_recv: recv,
    });
    if !first_pairing {
        timeout(CHANNEL_WAIT, transport.open_all_channels())
            .await
            .map_err(|_| TransportError::Timeout)??;
    }
    Ok(transport)
}

async fn server_handshake(
    conn: Connection,
    endpoint: Endpoint,
    identity: KeyPair,
    expected_peer: Option<[u8; PUBKEY_BYTES]>,
    capabilities: u32,
    display_name: String,
    pairing: Option<Arc<StdMutex<QrPairingMode>>>,
) -> Result<QuicTransport, TransportError> {
    let (mut send, mut recv) = conn
        .accept_bi()
        .await
        .map_err(|e| connection_error("QUIC accept_bi failed", e))?;
    send.set_priority(stream_priority(STREAM_ID_HANDSHAKE))
        .map_err(|e| connection_error("QUIC set_priority failed", e))?;
    let mut channel = [0u8; 1];
    recv.read_exact(&mut channel)
        .await
        .map_err(|e| connection_error("QUIC channel byte read failed", e))?;
    if channel[0] as u32 != STREAM_ID_HANDSHAKE {
        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
            "first QUIC stream must be the handshake channel".into(),
        )));
    }

    let peer_pubkey = read_pubkey_frame(&mut recv).await?;
    let peer_key = PublicKey::from_slice(&peer_pubkey).map_err(TransportError::Crypto)?;
    let mut first_pairing = verify_peer_identity(expected_peer, &peer_key)?;

    let local_pubkey = identity.public().0;
    write_pubkey_frame(&mut send, &local_pubkey).await?;

    let mut state = HandshakeState::new();
    state.mark_pubkey_received()?;
    state.mark_pubkey_sent()?;
    let keys = derive_keys(&identity, &peer_pubkey, false)?;
    state.mark_keys_derived()?;

    let local_negotiation = CapabilityNegotiation {
        protocol_version: PROTOCOL_VERSION,
        capabilities,
        display_name,
    };
    local_negotiation
        .validate()
        .map_err(TransportError::Protocol)?;
    let remote_negotiation = read_capability_frame(&mut recv).await?;
    let negotiated = negotiate_capabilities(&local_negotiation, &remote_negotiation)
        .map_err(TransportError::Protocol)?;
    write_capability_frame(&mut send, &local_negotiation).await?;
    state.mark_negotiated()?;

    if let Some(mode) = pairing {
        let proof = mode
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .issue_proof(now_ms(), &peer_key, &identity.public())
            .map_err(|e| TransportError::Connection(format!("QR pairing rejected: {e}")))?;
        write_plain_frame(&mut send, FRAME_TYPE_PAIRING_PROOF, &proof.encode()).await?;
        let accepted = match read_plain_frame(&mut recv).await {
            Ok((frame_type, payload)) => {
                frame_type == FRAME_TYPE_PAIRING_ACK && pairing_ack_valid(&payload)
            }
            Err(_) => false,
        };
        if !accepted {
            let _ = mode
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_failed_attempt();
            return Err(TransportError::Connection("QR pairing ack rejected".into()));
        }
        mode.lock()
            .unwrap_or_else(|e| e.into_inner())
            .complete_issuer();
        first_pairing = false;
    }

    let sas = sas_for(&identity.public(), &peer_key);
    Ok(build_transport(BuildArgs {
        conn,
        endpoint,
        role: Role::Server,
        keys,
        peer_identity: peer_pubkey,
        sas,
        capabilities: negotiated,
        first_pairing,
        handshake_send: send,
        handshake_recv: recv,
    }))
}

struct BuildArgs {
    conn: Connection,
    endpoint: Endpoint,
    role: Role,
    keys: QuicKeys,
    peer_identity: [u8; PUBKEY_BYTES],
    sas: String,
    capabilities: u32,
    first_pairing: bool,
    handshake_send: SendStream,
    handshake_recv: RecvStream,
}

fn build_transport(args: BuildArgs) -> QuicTransport {
    let keys = Arc::new(args.keys);
    let replay_guard = Arc::new(Mutex::new(ReplayGuard::new()));
    let channels = Arc::new(Channels::new());
    let (inbound_tx, inbound) = mpsc::channel(INBOUND_QUEUE);
    let authorized = Arc::new(AtomicBool::new(!args.first_pairing));

    spawn_handshake_reader(args.handshake_recv, inbound_tx.clone());
    if args.role == Role::Server {
        spawn_accept_loop(
            args.conn.clone(),
            keys.clone(),
            replay_guard.clone(),
            channels.clone(),
            inbound_tx.clone(),
            args.capabilities,
            authorized.clone(),
        );
    }

    QuicTransport {
        conn: args.conn,
        _endpoint: args.endpoint,
        role: args.role,
        keys,
        peer_identity: args.peer_identity,
        sas: args.sas,
        capabilities: args.capabilities,
        authorized,
        inbound,
        inbound_tx,
        handshake_tx: Arc::new(Mutex::new(args.handshake_send)),
        channels,
        open_lock: Mutex::new(()),
        replay_guard,
        heartbeat_seq: AtomicU64::new(0),
        connected: true,
    }
}

fn spawn_accept_loop(
    conn: Connection,
    keys: Arc<QuicKeys>,
    replay_guard: Arc<Mutex<ReplayGuard>>,
    channels: Arc<Channels>,
    inbound_tx: mpsc::Sender<IncomingFrame>,
    capabilities: u32,
    authorized: Arc<AtomicBool>,
) {
    tokio::spawn(async move {
        loop {
            let (mut send, mut recv) = match conn.accept_bi().await {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let keys = keys.clone();
            let replay_guard = replay_guard.clone();
            let channels = channels.clone();
            let inbound_tx = inbound_tx.clone();
            let authorized = authorized.clone();
            tokio::spawn(async move {
                let mut channel_byte = [0u8; 1];
                if recv.read_exact(&mut channel_byte).await.is_err() {
                    let _ = send.reset(2u32.into());
                    return;
                }
                let channel = channel_byte[0] as u32;
                let capability = capability_for_channel(channel);
                if capability.is_none()
                    || capability.is_some_and(|bit| capabilities & bit == 0)
                    || !authorized.load(Ordering::Acquire)
                {
                    let _ = recv.stop(3u32.into());
                    let _ = send.reset(3u32.into());
                    return;
                }
                if send.set_priority(stream_priority(channel)).is_err() {
                    let _ = recv.stop(2u32.into());
                    let _ = send.reset(2u32.into());
                    return;
                }
                let sender = Arc::new(Mutex::new(ChannelSender {
                    stream: send,
                    next_seq: 0,
                }));
                if !channels.insert(channel, sender).await {
                    let _ = recv.stop(2u32.into());
                    return;
                }
                spawn_data_reader(recv, channel, keys, replay_guard, inbound_tx);
            });
        }
    });
}

fn spawn_data_reader(
    mut recv: RecvStream,
    channel: u32,
    keys: Arc<QuicKeys>,
    replay_guard: Arc<Mutex<ReplayGuard>>,
    inbound_tx: mpsc::Sender<IncomingFrame>,
) {
    tokio::spawn(async move {
        let mut decoder = EnvelopeDecoder::new();
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            let n = match recv.read(&mut buf).await {
                Ok(Some(n)) => n,
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "[quic] stream read failed");
                    break;
                }
            };
            decoder.feed(&buf[..n]);
            loop {
                match decoder.next_frame() {
                    Ok(Some(envelope)) => {
                        let opened = {
                            let mut guard = replay_guard.lock().await;
                            open_frame(&envelope, channel, &keys.rx, &mut guard)
                        };
                        match opened {
                            Ok(payload) => {
                                let frame = IncomingFrame {
                                    stream_id: envelope.stream_id,
                                    frame_type: envelope.frame_type,
                                    seq: envelope.seq,
                                    payload,
                                };
                                if inbound_tx.send(frame).await.is_err() {
                                    return;
                                }
                            }
                            Err(error) => {
                                tracing::warn!(%error, "[quic] dropped unauthenticated frame");
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(%error, "[quic] malformed stream frame");
                        return;
                    }
                }
            }
        }
    });
}

fn spawn_handshake_reader(mut recv: RecvStream, inbound_tx: mpsc::Sender<IncomingFrame>) {
    tokio::spawn(async move {
        let mut decoder = PlainFrameDecoder::new();
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            let n = match recv.read(&mut buf).await {
                Ok(Some(n)) => n,
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "[quic] handshake stream read failed");
                    break;
                }
            };
            decoder.feed(&buf[..n]);
            loop {
                match decoder.next_frame() {
                    Ok(Some((frame_type, payload))) => {
                        let frame = IncomingFrame {
                            stream_id: STREAM_ID_HANDSHAKE,
                            frame_type,
                            seq: 0,
                            payload,
                        };
                        if inbound_tx.send(frame).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(%error, "[quic] malformed handshake stream frame");
                        return;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_priorities_match_the_blueprint_order() {
        assert_eq!(stream_priority(STREAM_ID_HANDSHAKE), 0);
        assert_eq!(stream_priority(STREAM_ID_INPUT_CONTROL), 0);
        assert!(stream_priority(STREAM_ID_INPUT_CONTROL) < stream_priority(STREAM_ID_VIDEO));
        assert!(stream_priority(STREAM_ID_VIDEO) < stream_priority(STREAM_ID_AUDIO));
        assert!(stream_priority(STREAM_ID_AUDIO) < stream_priority(STREAM_ID_CLIPBOARD));
        assert_eq!(
            stream_priority(STREAM_ID_CLIPBOARD),
            stream_priority(STREAM_ID_NOTIFICATIONS)
        );
        assert!(
            stream_priority(STREAM_ID_NOTIFICATIONS) < stream_priority(STREAM_ID_FILE_TRANSFER)
        );
    }

    #[test]
    fn channel_table_matches_phase_2e_contract() {
        assert_eq!(capability_for_channel(0), None);
        assert_eq!(
            capability_for_channel(STREAM_ID_VIDEO),
            Some(CAPABILITY_VIDEO)
        );
        assert_eq!(
            capability_for_channel(STREAM_ID_AUDIO),
            Some(CAPABILITY_AUDIO)
        );
        assert_eq!(
            capability_for_channel(STREAM_ID_INPUT_CONTROL),
            Some(CAPABILITY_CONTROL)
        );
        assert_eq!(
            capability_for_channel(STREAM_ID_CLIPBOARD),
            Some(CAPABILITY_CLIPBOARD)
        );
        assert_eq!(
            capability_for_channel(STREAM_ID_NOTIFICATIONS),
            Some(CAPABILITY_NOTIFICATIONS)
        );
        assert_eq!(
            capability_for_channel(STREAM_ID_FILE_TRANSFER),
            Some(CAPABILITY_FILE_TRANSFER)
        );
        assert_eq!(capability_for_channel(7), None);
    }

    #[test]
    fn bitrate_hint_is_clamped_to_the_spec_range() {
        assert_eq!(hint_kbps(0), ABR_MIN_BITRATE_KBPS);
        assert_eq!(hint_kbps(8_000_000), 8_000);
        assert_eq!(hint_kbps(100_000_000), ABR_MAX_BITRATE_KBPS);
    }

    #[test]
    fn client_uses_only_kwik_supported_key_share() {
        let names: Vec<_> = client_crypto_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(names, vec![rustls::NamedGroup::secp256r1]);
    }

    #[test]
    fn invalid_config_fails_before_any_network_io() {
        let mut config = QuicConfig::new(KeyPair::generate(), "  ");
        assert!(validate_config(&config).is_err());
        config.display_name = "desktop".into();
        config.capabilities = 1 << 31;
        assert!(validate_config(&config).is_err());
    }
}
