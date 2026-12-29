// Phase 2a append-only protocol extension: message types and strict bounded
// codecs for audio, notifications, file transfer, capability negotiation and
// heartbeat/ABR. Existing video/control/session-info wire bytes are untouched.
//
// Payload encoding matches bincode's default layout (little-endian, fixed
// integers, u64 length prefixes) for `encode`; `decode` is a hand-written
// fail-closed reader that checks every length against the per-field cap
// before allocating, and rejects truncation/trailing bytes/invalid values.

use crate::error::ProtocolError;
use serde::{Deserialize, Serialize};

// Stream IDs from PHASE_2 §3 (QUIC channel table). The legacy USB control
// envelope keeps its frozen `transport::common::CONTROL_STREAM_ID = 2`.
pub const STREAM_ID_HANDSHAKE: u32 = 0;
pub const STREAM_ID_VIDEO: u32 = 1;
pub const STREAM_ID_AUDIO: u32 = 2;
pub const STREAM_ID_INPUT_CONTROL: u32 = 3;
pub const STREAM_ID_CLIPBOARD: u32 = 4;
pub const STREAM_ID_NOTIFICATIONS: u32 = 5;
pub const STREAM_ID_FILE_TRANSFER: u32 = 6;

// Raw envelope frame_type values — append-only after prior 0x02/0x03/0x05.
pub const FRAME_TYPE_AUDIO: u32 = 0x06;
pub const FRAME_TYPE_NOTIFICATION: u32 = 0x07;
pub const FRAME_TYPE_NOTIFICATION_REPLY: u32 = 0x08;
pub const FRAME_TYPE_FILE_TRANSFER_HEADER: u32 = 0x09;
pub const FRAME_TYPE_FILE_CHUNK: u32 = 0x0A;
pub const FRAME_TYPE_FILE_RESUME: u32 = 0x0B;
pub const FRAME_TYPE_FILE_HASH: u32 = 0x0C;
pub const FRAME_TYPE_CAPABILITY_NEGOTIATION: u32 = 0x0D;
pub const FRAME_TYPE_HEARTBEAT: u32 = 0x0E;
pub const FRAME_TYPE_ABR_FEEDBACK: u32 = 0x0F;
pub const FRAME_TYPE_HANDOFF_ACK: u32 = 0x10;
pub const FRAME_TYPE_PAIRING_PROOF: u32 = 0x11;
pub const FRAME_TYPE_PAIRING_ACK: u32 = 0x12;
pub const FRAME_TYPE_VIDEO_CAPABILITIES: u32 = 0x13;
pub const FRAME_TYPE_VIDEO_SETTINGS: u32 = 0x14;

// Handoff acknowledgement (`[1B version=1][1B transport][1B accepted]
// [8B LE session_id]`, 11 bytes) carried plaintext on stream 0.
pub const HANDOFF_ACK_VERSION: u8 = 1;
pub const HANDOFF_ACK_BYTES: usize = 11;

// Audio (Opus 48 kHz, 20 ms frames).
pub const AUDIO_OPUS_SAMPLE_RATE_HZ: u32 = 48_000;
pub const AUDIO_OPUS_FRAME_DURATION_MS: u16 = 20;
pub const AUDIO_OPUS_MAX_BYTES: usize = 8_192;
pub const AUDIO_MAX_CHANNELS: u8 = 2;

// Notification + quick reply.
pub const NOTIFICATION_APP_NAME_MAX_BYTES: usize = 128;
pub const NOTIFICATION_TITLE_MAX_BYTES: usize = 256;
pub const NOTIFICATION_BODY_MAX_BYTES: usize = 4096;
pub const NOTIFICATION_ICON_MAX_BYTES: usize = 65_536;
pub const QUICK_REPLY_TEXT_MAX_BYTES: usize = 4096;

// File transfer (256 KiB default chunks, resumable, SHA-256).
pub const FILE_CHUNK_DEFAULT_BYTES: usize = 262_144;
pub const FILE_CHUNK_MAX_BYTES: usize = 262_144;
pub const FILE_NAME_MAX_BYTES: usize = 255;
pub const FILE_SHA256_LEN: usize = 32;

// Capability/version negotiation. Capability IDs and version bounds come from
// the generated registry (`protocol/v0/capabilities.json`).
pub use super::capabilities_generated::*;
pub const CAPABILITY_DISPLAY_NAME_MAX_BYTES: usize = 64;

// Heartbeat/ABR (adaptive 1–25 Mbps).
pub const ABR_MIN_BITRATE_KBPS: u32 = 1_000;
pub const ABR_MAX_BITRATE_KBPS: u32 = 25_000;
pub const ABR_MAX_RTT_US: u32 = 60_000_000;
pub const ABR_MAX_DECODE_P50_US: u32 = 60_000_000;

// Video codecs and quality bounds (#100). Codec ids are append-only.
pub const VIDEO_CODEC_H264: u8 = 0;
pub const VIDEO_CODEC_H265: u8 = 1;
pub const VIDEO_CAPABILITIES_MAX_CODECS: usize = 2;
pub const VIDEO_MAX_DIMENSION: u32 = 8_192;
pub const VIDEO_MIN_MAX_SIZE: u32 = 64;
pub const VIDEO_MAX_FPS: u16 = 120;

fn invalid(message: impl Into<String>) -> ProtocolError {
    ProtocolError::InvalidFrame(message.into())
}

fn validate_display_name(name: &str) -> Result<(), ProtocolError> {
    if name.is_empty() || name.len() > CAPABILITY_DISPLAY_NAME_MAX_BYTES {
        return Err(invalid("display name length out of bounds"));
    }
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(invalid("display name is not displayable"));
    }
    Ok(())
}

pub fn validate_file_name(name: &str) -> Result<(), ProtocolError> {
    if name.is_empty() || name.len() > FILE_NAME_MAX_BYTES {
        return Err(invalid("file name length out of bounds"));
    }
    if name == "." || name == ".." {
        return Err(invalid("file name is a path component"));
    }
    if name
        .chars()
        .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return Err(invalid("file name contains forbidden characters"));
    }
    Ok(())
}

struct WireReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        if self.remaining() < n {
            return Err(invalid("truncated frame"));
        }
        let start = self.pos;
        self.pos += n;
        Ok(&self.bytes[start..self.pos])
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, ProtocolError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid bool encoding")),
        }
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn bytes(&mut self, max: usize) -> Result<Vec<u8>, ProtocolError> {
        let len = self.u64()?;
        if len > max as u64 || len > self.remaining() as u64 {
            return Err(invalid("byte length out of bounds"));
        }
        // `len` is now bounded by both the field cap and remaining input.
        Ok(self.take(len as usize)?.to_vec())
    }

    fn string(&mut self, max: usize) -> Result<String, ProtocolError> {
        let len = self.u64()?;
        if len > max as u64 || len > self.remaining() as u64 {
            return Err(invalid("string length out of bounds"));
        }
        let raw = self.take(len as usize)?;
        let text = std::str::from_utf8(raw).map_err(|_| invalid("invalid UTF-8"))?;
        Ok(text.to_string())
    }

    fn optional_bytes(&mut self, max: usize) -> Result<Option<Vec<u8>>, ProtocolError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.bytes(max)?)),
            _ => Err(invalid("invalid Option encoding")),
        }
    }

    fn optional_u64(&mut self) -> Result<Option<u64>, ProtocolError> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.u64()?)),
            _ => Err(invalid("invalid Option encoding")),
        }
    }

    fn finish(self) -> Result<(), ProtocolError> {
        if self.pos != self.bytes.len() {
            return Err(invalid("trailing bytes after frame"));
        }
        Ok(())
    }
}

fn encode<T: Serialize + Validate>(value: &T) -> Result<Vec<u8>, ProtocolError> {
    value.validate()?;
    bincode::serialize(value).map_err(|e| invalid(e.to_string()))
}

trait Validate {
    fn validate(&self) -> Result<(), ProtocolError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioFrame {
    pub seq: u64,
    pub timestamp_us: u64,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub opus: Vec<u8>,
}

impl Validate for AudioFrame {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.sample_rate_hz != AUDIO_OPUS_SAMPLE_RATE_HZ {
            return Err(invalid("unsupported Opus sample rate"));
        }
        if self.channels == 0 || self.channels > AUDIO_MAX_CHANNELS {
            return Err(invalid("audio channel count out of bounds"));
        }
        if self.opus.is_empty() || self.opus.len() > AUDIO_OPUS_MAX_BYTES {
            return Err(invalid("Opus payload length out of bounds"));
        }
        Ok(())
    }
}

impl AudioFrame {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let frame = Self {
            seq: r.u64()?,
            timestamp_us: r.u64()?,
            sample_rate_hz: r.u32()?,
            channels: r.u8()?,
            opus: r.bytes(AUDIO_OPUS_MAX_BYTES)?,
        };
        r.finish()?;
        frame.validate()?;
        Ok(frame)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationMessage {
    pub id: u64,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub supports_quick_reply: bool,
    pub icon: Option<Vec<u8>>,
}

impl Validate for NotificationMessage {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.app_name.is_empty() || self.app_name.len() > NOTIFICATION_APP_NAME_MAX_BYTES {
            return Err(invalid("notification app_name length out of bounds"));
        }
        if self.title.len() > NOTIFICATION_TITLE_MAX_BYTES {
            return Err(invalid("notification title length out of bounds"));
        }
        if self.body.len() > NOTIFICATION_BODY_MAX_BYTES {
            return Err(invalid("notification body length out of bounds"));
        }
        if let Some(icon) = &self.icon {
            if icon.is_empty() || icon.len() > NOTIFICATION_ICON_MAX_BYTES {
                return Err(invalid("notification icon length out of bounds"));
            }
        }
        Ok(())
    }
}

impl NotificationMessage {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let notification = Self {
            id: r.u64()?,
            app_name: r.string(NOTIFICATION_APP_NAME_MAX_BYTES)?,
            title: r.string(NOTIFICATION_TITLE_MAX_BYTES)?,
            body: r.string(NOTIFICATION_BODY_MAX_BYTES)?,
            timestamp_ms: r.u64()?,
            supports_quick_reply: r.bool()?,
            icon: r.optional_bytes(NOTIFICATION_ICON_MAX_BYTES)?,
        };
        r.finish()?;
        notification.validate()?;
        Ok(notification)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickReply {
    pub notification_id: u64,
    pub text: String,
}

impl Validate for QuickReply {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.text.is_empty() || self.text.len() > QUICK_REPLY_TEXT_MAX_BYTES {
            return Err(invalid("quick reply text length out of bounds"));
        }
        Ok(())
    }
}

impl QuickReply {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let reply = Self {
            notification_id: r.u64()?,
            text: r.string(QUICK_REPLY_TEXT_MAX_BYTES)?,
        };
        r.finish()?;
        reply.validate()?;
        Ok(reply)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTransferHeader {
    pub transfer_id: u64,
    pub file_name: String,
    pub total_size: u64,
    pub chunk_size: u32,
    pub resume_offset: u64,
    pub sha256: [u8; FILE_SHA256_LEN],
}

impl Validate for FileTransferHeader {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_file_name(&self.file_name)?;
        if self.chunk_size == 0 || self.chunk_size as usize > FILE_CHUNK_MAX_BYTES {
            return Err(invalid("file chunk_size out of bounds"));
        }
        if self.resume_offset > self.total_size {
            return Err(invalid("file resume_offset exceeds total_size"));
        }
        Ok(())
    }
}

impl FileTransferHeader {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let header = Self {
            transfer_id: r.u64()?,
            file_name: r.string(FILE_NAME_MAX_BYTES)?,
            total_size: r.u64()?,
            chunk_size: r.u32()?,
            resume_offset: r.u64()?,
            sha256: r.array()?,
        };
        r.finish()?;
        header.validate()?;
        Ok(header)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChunk {
    pub transfer_id: u64,
    pub offset: u64,
    pub data: Vec<u8>,
}

impl Validate for FileChunk {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.data.is_empty() || self.data.len() > FILE_CHUNK_MAX_BYTES {
            return Err(invalid("file chunk data length out of bounds"));
        }
        if self.offset.checked_add(self.data.len() as u64).is_none() {
            return Err(invalid("file chunk offset overflow"));
        }
        Ok(())
    }
}

impl FileChunk {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let chunk = Self {
            transfer_id: r.u64()?,
            offset: r.u64()?,
            data: r.bytes(FILE_CHUNK_MAX_BYTES)?,
        };
        r.finish()?;
        chunk.validate()?;
        Ok(chunk)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResume {
    pub transfer_id: u64,
    pub next_offset: u64,
}

impl Validate for FileResume {
    fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl FileResume {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let resume = Self {
            transfer_id: r.u64()?,
            next_offset: r.u64()?,
        };
        r.finish()?;
        Ok(resume)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHashHeader {
    pub transfer_id: u64,
    pub offset: u64,
    pub sha256: [u8; FILE_SHA256_LEN],
}

impl Validate for FileHashHeader {
    fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl FileHashHeader {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let hash = Self {
            transfer_id: r.u64()?,
            offset: r.u64()?,
            sha256: r.array()?,
        };
        r.finish()?;
        Ok(hash)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityNegotiation {
    pub protocol_version: u16,
    pub capabilities: u32,
    pub display_name: String,
}

impl Validate for CapabilityNegotiation {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.protocol_version < MIN_SUPPORTED_PROTOCOL_VERSION
            || self.protocol_version > PROTOCOL_VERSION
        {
            return Err(invalid("unsupported protocol version"));
        }
        if self.capabilities & !KNOWN_CAPABILITIES != 0 {
            return Err(invalid("unknown capability bits"));
        }
        validate_display_name(&self.display_name)
    }
}

impl CapabilityNegotiation {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let negotiation = Self {
            protocol_version: r.u16()?,
            capabilities: r.u32()?,
            display_name: r.string(CAPABILITY_DISPLAY_NAME_MAX_BYTES)?,
        };
        r.finish()?;
        negotiation.validate()?;
        Ok(negotiation)
    }
}

/// Intersect the capabilities both peers support after validating versions.
pub fn negotiate_capabilities(
    local: &CapabilityNegotiation,
    remote: &CapabilityNegotiation,
) -> Result<u32, ProtocolError> {
    local.validate()?;
    remote.validate()?;
    Ok(local.capabilities & remote.capabilities & KNOWN_CAPABILITIES)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub seq: u64,
    pub timestamp_us: u64,
    pub reply_to: Option<u64>,
}

impl Validate for Heartbeat {
    fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }
}

impl Heartbeat {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let heartbeat = Self {
            seq: r.u64()?,
            timestamp_us: r.u64()?,
            reply_to: r.optional_u64()?,
        };
        r.finish()?;
        Ok(heartbeat)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbrFeedback {
    pub seq: u64,
    pub rtt_us: u32,
    pub decode_p50_us: u32,
    pub target_bitrate_kbps: u32,
}

impl Validate for AbrFeedback {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.rtt_us > ABR_MAX_RTT_US {
            return Err(invalid("ABR rtt_us out of bounds"));
        }
        if self.decode_p50_us > ABR_MAX_DECODE_P50_US {
            return Err(invalid("ABR decode_p50_us out of bounds"));
        }
        if self.target_bitrate_kbps < ABR_MIN_BITRATE_KBPS
            || self.target_bitrate_kbps > ABR_MAX_BITRATE_KBPS
        {
            return Err(invalid("ABR target bitrate out of bounds"));
        }
        Ok(())
    }
}

impl AbrFeedback {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let feedback = Self {
            seq: r.u64()?,
            rtt_us: r.u32()?,
            decode_p50_us: r.u32()?,
            target_bitrate_kbps: r.u32()?,
        };
        r.finish()?;
        feedback.validate()?;
        Ok(feedback)
    }
}

/// Per-codec hardware encoder capability reported by the device during the
/// stream-0 handshake (`FRAME_TYPE_VIDEO_CAPABILITIES`, 0x13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCodecSupport {
    pub codec: u8,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u16,
    pub min_bitrate_kbps: u32,
    pub max_bitrate_kbps: u32,
}

impl Validate for VideoCodecSupport {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.codec != VIDEO_CODEC_H264 && self.codec != VIDEO_CODEC_H265 {
            return Err(invalid("unsupported video codec"));
        }
        if self.max_width == 0
            || self.max_height == 0
            || self.max_width > VIDEO_MAX_DIMENSION
            || self.max_height > VIDEO_MAX_DIMENSION
        {
            return Err(invalid("video dimensions out of bounds"));
        }
        if self.max_fps == 0 || self.max_fps > VIDEO_MAX_FPS {
            return Err(invalid("video max_fps out of bounds"));
        }
        if self.min_bitrate_kbps < ABR_MIN_BITRATE_KBPS
            || self.max_bitrate_kbps > ABR_MAX_BITRATE_KBPS
            || self.min_bitrate_kbps > self.max_bitrate_kbps
        {
            return Err(invalid("video bitrate range out of bounds"));
        }
        Ok(())
    }
}

impl VideoCodecSupport {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }
}

/// Device video codec/quality support, exchanged on stream 0 after
/// capability negotiation when `CAPABILITY_VIDEO` is negotiated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCapabilities {
    pub codecs: Vec<VideoCodecSupport>,
}

impl Validate for VideoCapabilities {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.codecs.len() > VIDEO_CAPABILITIES_MAX_CODECS {
            return Err(invalid("too many video codecs"));
        }
        let mut seen = [false; 2];
        for support in &self.codecs {
            support.validate()?;
            let index = support.codec as usize;
            if index >= seen.len() || seen[index] {
                return Err(invalid("duplicate video codec"));
            }
            seen[index] = true;
        }
        Ok(())
    }
}

impl VideoCapabilities {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    /// Support entry for one wire codec id, if the device advertises it.
    pub fn support_for(&self, codec: u8) -> Option<&VideoCodecSupport> {
        self.codecs.iter().find(|support| support.codec == codec)
    }

    /// Fail-closed negotiation check (#101): the selected settings must fit
    /// one advertised encoder. `max_size == 0` (native) is always in bounds.
    pub fn supports_settings(&self, settings: &VideoSettings) -> Result<(), ProtocolError> {
        settings.validate()?;
        let support = self
            .support_for(settings.codec)
            .ok_or_else(|| invalid("video codec not supported by device"))?;
        if settings.max_fps > support.max_fps {
            return Err(invalid("video fps not supported by device"));
        }
        if settings.bitrate_kbps < support.min_bitrate_kbps
            || settings.bitrate_kbps > support.max_bitrate_kbps
        {
            return Err(invalid("video bitrate not supported by device"));
        }
        if settings.max_size != 0
            && settings.max_size > support.max_width.max(support.max_height)
        {
            return Err(invalid("video max_size exceeds device encoder"));
        }
        Ok(())
    }

    /// Connect-time negotiation (#101): clamp a persisted protocol-valid
    /// selection into one advertised encoder. Prefer the requested codec,
    /// fall back to the first advertised codec; oversize fps/bitrate/size are
    /// clamped rather than silently dropped.
    pub fn clamp_settings(&self, requested: &VideoSettings) -> Result<VideoSettings, ProtocolError> {
        requested.validate()?;
        let support = self
            .support_for(requested.codec)
            .or_else(|| self.codecs.first())
            .ok_or_else(|| invalid("device advertised no video codec"))?;
        let max_edge = support.max_width.max(support.max_height);
        let max_size = if requested.max_size == 0 || max_edge < VIDEO_MIN_MAX_SIZE {
            0
        } else {
            requested.max_size.clamp(VIDEO_MIN_MAX_SIZE, max_edge)
        };
        let clamped = VideoSettings {
            codec: support.codec,
            max_size,
            max_fps: requested.max_fps.min(support.max_fps),
            bitrate_kbps: requested
                .bitrate_kbps
                .clamp(support.min_bitrate_kbps, support.max_bitrate_kbps),
        };
        debug_assert!(self.supports_settings(&clamped).is_ok());
        Ok(clamped)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let count = r.u64()?;
        if count > VIDEO_CAPABILITIES_MAX_CODECS as u64 {
            return Err(invalid("too many video codecs"));
        }
        let mut codecs = Vec::with_capacity(count as usize);
        for _ in 0..count {
            codecs.push(VideoCodecSupport {
                codec: r.u8()?,
                max_width: r.u32()?,
                max_height: r.u32()?,
                max_fps: r.u16()?,
                min_bitrate_kbps: r.u32()?,
                max_bitrate_kbps: r.u32()?,
            });
        }
        r.finish()?;
        let capabilities = Self { codecs };
        capabilities.validate()?;
        Ok(capabilities)
    }
}

/// Desktop→device live video quality selection (`FRAME_TYPE_VIDEO_SETTINGS`,
/// 0x14). `max_size` is the longest edge cap; 0 means no scaling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSettings {
    pub codec: u8,
    pub max_size: u32,
    pub max_fps: u16,
    pub bitrate_kbps: u32,
}

impl Validate for VideoSettings {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.codec != VIDEO_CODEC_H264 && self.codec != VIDEO_CODEC_H265 {
            return Err(invalid("unsupported video codec"));
        }
        if self.max_size != 0
            && (self.max_size < VIDEO_MIN_MAX_SIZE || self.max_size > VIDEO_MAX_DIMENSION)
        {
            return Err(invalid("video max_size out of bounds"));
        }
        if self.max_fps == 0 || self.max_fps > VIDEO_MAX_FPS {
            return Err(invalid("video max_fps out of bounds"));
        }
        if self.bitrate_kbps < ABR_MIN_BITRATE_KBPS || self.bitrate_kbps > ABR_MAX_BITRATE_KBPS {
            return Err(invalid("video bitrate out of bounds"));
        }
        Ok(())
    }
}

impl VideoSettings {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        Validate::validate(self)
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        encode(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = WireReader::new(bytes);
        let settings = Self {
            codec: r.u8()?,
            max_size: r.u32()?,
            max_fps: r.u16()?,
            bitrate_kbps: r.u32()?,
        };
        r.finish()?;
        settings.validate()?;
        Ok(settings)
    }
}

/// Handoff transport selector byte (`0 = USB`, `1 = LAN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffTransport {
    Usb,
    Lan,
}

impl HandoffTransport {
    pub fn code(self) -> u8 {
        match self {
            Self::Usb => 0,
            Self::Lan => 1,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Usb),
            1 => Some(Self::Lan),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffAck {
    pub session_id: u64,
    pub transport: HandoffTransport,
    pub accepted: bool,
}

impl HandoffAck {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        // Android stores the session id as a non-negative signed long.
        if self.session_id > i64::MAX as u64 {
            return Err(invalid("handoff session id out of bounds"));
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let mut out = Vec::with_capacity(HANDOFF_ACK_BYTES);
        out.push(HANDOFF_ACK_VERSION);
        out.push(self.transport.code());
        out.push(u8::from(self.accepted));
        out.extend_from_slice(&self.session_id.to_le_bytes());
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.len() != HANDOFF_ACK_BYTES {
            return Err(invalid("handoff ack length mismatch"));
        }
        let mut r = WireReader::new(bytes);
        if r.u8()? != HANDOFF_ACK_VERSION {
            return Err(invalid("unsupported handoff ack version"));
        }
        let transport = HandoffTransport::from_code(r.u8()?)
            .ok_or_else(|| invalid("invalid handoff transport"))?;
        let accepted = r.bool()?;
        let session_id = r.u64()?;
        r.finish()?;
        let ack = Self {
            session_id,
            transport,
            accepted,
        };
        ack.validate()?;
        Ok(ack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handoff_ack_matches_android_11_byte_layout() {
        let ack = HandoffAck {
            session_id: 0x0102_0304_0506_0708,
            transport: HandoffTransport::Lan,
            accepted: true,
        };
        let bytes = ack.encode().unwrap();
        assert_eq!(bytes.len(), 11);
        assert_eq!(bytes[..3], [1, 1, 1]);
        assert_eq!(bytes[3..], 0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(HandoffAck::decode(&bytes).unwrap(), ack);

        let usb = HandoffAck {
            session_id: 7,
            transport: HandoffTransport::Usb,
            accepted: false,
        };
        assert_eq!(usb.encode().unwrap()[..3], [1, 0, 0]);
    }

    #[test]
    fn handoff_ack_rejects_malformed_values() {
        assert!(HandoffAck::decode(&[0u8; 10]).is_err());
        let mut bad_version = HandoffAck {
            session_id: 1,
            transport: HandoffTransport::Lan,
            accepted: true,
        }
        .encode()
        .unwrap();
        bad_version[0] = 2;
        assert!(HandoffAck::decode(&bad_version).is_err());

        let mut bad_transport = HandoffAck {
            session_id: 1,
            transport: HandoffTransport::Lan,
            accepted: true,
        }
        .encode()
        .unwrap();
        bad_transport[1] = 2;
        assert!(HandoffAck::decode(&bad_transport).is_err());

        let negative = HandoffAck {
            session_id: u64::MAX,
            transport: HandoffTransport::Lan,
            accepted: true,
        };
        assert!(negative.encode().is_err());
    }

    #[test]
    fn video_capabilities_match_bincode_layout_and_validate() {
        let caps = VideoCapabilities {
            codecs: vec![
                VideoCodecSupport {
                    codec: VIDEO_CODEC_H264,
                    max_width: 1920,
                    max_height: 1080,
                    max_fps: 60,
                    min_bitrate_kbps: 1_000,
                    max_bitrate_kbps: 25_000,
                },
                VideoCodecSupport {
                    codec: VIDEO_CODEC_H265,
                    max_width: 3840,
                    max_height: 2160,
                    max_fps: 60,
                    min_bitrate_kbps: 1_000,
                    max_bitrate_kbps: 25_000,
                },
            ],
        };
        let bytes = caps.encode().unwrap();
        assert_eq!(bytes.len(), 8 + 2 * 19);
        assert_eq!(VideoCapabilities::decode(&bytes).unwrap(), caps);

        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(VideoCapabilities::decode(&trailing).is_err());
        assert!(VideoCapabilities::decode(&bytes[..bytes.len() - 1]).is_err());
        let mut absurd = [0u8; 8];
        absurd.copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(VideoCapabilities::decode(&absurd).is_err());

        let mut bad = caps.clone();
        bad.codecs[0].codec = 2;
        assert!(bad.encode().is_err() && bad.validate().is_err());
        let mut duplicate = caps.clone();
        duplicate.codecs[1].codec = VIDEO_CODEC_H264;
        assert!(duplicate.encode().is_err());
        let mut too_many = caps.clone();
        too_many.codecs.push(caps.codecs[0].clone());
        assert!(too_many.encode().is_err());
        let mut bad_dims = caps.clone();
        bad_dims.codecs[0].max_width = 0;
        assert!(bad_dims.encode().is_err());
        let mut bad_fps = caps.clone();
        bad_fps.codecs[0].max_fps = VIDEO_MAX_FPS + 1;
        assert!(bad_fps.encode().is_err());
        let mut bad_bitrate = caps.clone();
        bad_bitrate.codecs[0].min_bitrate_kbps = 0;
        assert!(bad_bitrate.encode().is_err());
    }

    #[test]
    fn video_settings_match_bincode_layout_and_fail_closed() {
        let settings = VideoSettings {
            codec: VIDEO_CODEC_H265,
            max_size: 1920,
            max_fps: 60,
            bitrate_kbps: 12_000,
        };
        let bytes = settings.encode().unwrap();
        assert_eq!(bytes.len(), 11);
        assert_eq!(
            bytes,
            [1, 0x80, 0x07, 0x00, 0x00, 60, 0, 0xE0, 0x2E, 0x00, 0x00]
        );
        assert_eq!(VideoSettings::decode(&bytes).unwrap(), settings);
        assert!(VideoSettings::decode(&bytes[..10]).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(VideoSettings::decode(&trailing).is_err());

        for bad in [
            VideoSettings {
                codec: 2,
                ..settings.clone()
            },
            VideoSettings {
                max_size: 1,
                ..settings.clone()
            },
            VideoSettings {
                max_size: VIDEO_MAX_DIMENSION + 1,
                ..settings.clone()
            },
            VideoSettings {
                max_fps: 0,
                ..settings.clone()
            },
            VideoSettings {
                max_fps: VIDEO_MAX_FPS + 1,
                ..settings.clone()
            },
            VideoSettings {
                bitrate_kbps: 999,
                ..settings.clone()
            },
            VideoSettings {
                bitrate_kbps: 25_001,
                ..settings.clone()
            },
        ] {
            assert!(
                bad.validate().is_err(),
                "accepted invalid settings: {bad:?}"
            );
            assert!(bad.encode().is_err());
        }
        let native = VideoSettings {
            max_size: 0,
            ..settings
        };
        assert_eq!(
            VideoSettings::decode(&native.encode().unwrap()).unwrap(),
            native
        );
    }

    #[test]
    fn video_capabilities_negotiate_settings_fail_closed() {
        let caps = VideoCapabilities {
            codecs: vec![VideoCodecSupport {
                codec: VIDEO_CODEC_H264,
                max_width: 1920,
                max_height: 1080,
                max_fps: 30,
                min_bitrate_kbps: 1_000,
                max_bitrate_kbps: 8_000,
            }],
        };
        let ok = VideoSettings {
            codec: VIDEO_CODEC_H264,
            max_size: 1920,
            max_fps: 30,
            bitrate_kbps: 8_000,
        };
        assert!(caps.supports_settings(&ok).is_ok());
        assert!(caps
            .supports_settings(&VideoSettings {
                max_size: 0,
                ..ok.clone()
            })
            .is_ok());
        // Codec not advertised.
        assert!(caps
            .supports_settings(&VideoSettings {
                codec: VIDEO_CODEC_H265,
                ..ok.clone()
            })
            .is_err());
        // FPS above the device encoder ceiling.
        assert!(caps
            .supports_settings(&VideoSettings {
                max_fps: 31,
                ..ok.clone()
            })
            .is_err());
        // Bitrate outside the codec's advertised range.
        assert!(caps
            .supports_settings(&VideoSettings {
                bitrate_kbps: 999,
                ..ok.clone()
            })
            .is_err());
        assert!(caps
            .supports_settings(&VideoSettings {
                bitrate_kbps: 8_001,
                ..ok.clone()
            })
            .is_err());
        // Long edge above the encoder's larger dimension.
        assert!(caps
            .supports_settings(&VideoSettings {
                max_size: 1921,
                ..ok.clone()
            })
            .is_err());
        // Invalid wire settings still fail validation even with matching codec.
        assert!(caps
            .supports_settings(&VideoSettings {
                max_fps: 0,
                ..ok.clone()
            })
            .is_err());

        // Connect-time negotiation clamps codec/fps/bitrate/size into caps.
        let requested = VideoSettings {
            codec: VIDEO_CODEC_H265,
            max_size: 4096,
            max_fps: 120,
            bitrate_kbps: 20_000,
        };
        let negotiated = caps.clamp_settings(&requested).unwrap();
        assert_eq!(
            negotiated,
            VideoSettings {
                codec: VIDEO_CODEC_H264,
                max_size: 1920,
                max_fps: 30,
                bitrate_kbps: 8_000,
            }
        );
        assert!(caps.clamp_settings(&VideoSettings {
            bitrate_kbps: 500,
            ..ok
        })
        .is_err());
        assert!(VideoCapabilities { codecs: vec![] }
            .clamp_settings(&requested)
            .is_err());
    }
}
