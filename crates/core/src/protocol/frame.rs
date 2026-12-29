// Frame types: VideoFrame (0x02), ControlEvent (0x03), SESSION_INFO (0x05),
// plus Phase 2a append-only raw envelope types 0x06..=0x0F.
//
// `FrameType` serde discriminants remain declaration-order (0, 1) for the
// existing bincode `Frame` bytes; the `repr`/TryFrom values are the raw
// envelope frame_type field used by control/session-info frames.

use crate::crypto::aead::Ciphertext;
use crate::error::{CryptoError, ProtocolError};
use crate::protocol::control::ControlEvent;
use serde::{Deserialize, Serialize};

// Re-export the Phase 2a message types/constants under `protocol::frame` too,
// next to the existing Frame/VideoFrame definitions.
pub use crate::protocol::continuity::*;

/// G1: desktop→device display-name frame (raw envelope frame_type 0x05).
pub const SESSION_INFO_FRAME_TYPE: u32 = 0x05;
/// Maximum UTF-8 byte length of a display name (1..=64 inclusive).
pub const SESSION_INFO_MAX_BYTES: usize = 64;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameType {
    VideoFrame = 0x02,
    ControlEvent = 0x03,
    SessionInfo = 0x05,
    AudioFrame = 0x06,
    Notification = 0x07,
    NotificationReply = 0x08,
    FileTransferHeader = 0x09,
    FileChunk = 0x0A,
    FileResume = 0x0B,
    FileHash = 0x0C,
    CapabilityNegotiation = 0x0D,
    Heartbeat = 0x0E,
    AbrFeedback = 0x0F,
    /// USB device→desktop sealed `VideoCapabilities` report (#101);
    /// declaration index 13 preserves all existing bincode discriminants.
    VideoCapabilities = 0x13,
    /// USB device→desktop sealed 16-hex discovery fingerprint (#101) so
    /// per-device registry prefs apply over USB too; index 14 appended.
    DeviceIdentity = 0x15,
}

impl TryFrom<u8> for FrameType {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, CryptoError> {
        match value {
            0x02 => Ok(FrameType::VideoFrame),
            0x03 => Ok(FrameType::ControlEvent),
            0x05 => Ok(FrameType::SessionInfo),
            0x06 => Ok(FrameType::AudioFrame),
            0x07 => Ok(FrameType::Notification),
            0x08 => Ok(FrameType::NotificationReply),
            0x09 => Ok(FrameType::FileTransferHeader),
            0x0A => Ok(FrameType::FileChunk),
            0x0B => Ok(FrameType::FileResume),
            0x0C => Ok(FrameType::FileHash),
            0x0D => Ok(FrameType::CapabilityNegotiation),
            0x0E => Ok(FrameType::Heartbeat),
            0x0F => Ok(FrameType::AbrFeedback),
            0x13 => Ok(FrameType::VideoCapabilities),
            0x15 => Ok(FrameType::DeviceIdentity),
            _ => Err(CryptoError::InvalidFrameType(value)),
        }
    }
}

/// Strict fail-closed validation for a received SESSION_INFO display name:
/// 1..=64 UTF-8 bytes, non-blank, no ISO control characters.
pub fn parse_session_info_name(bytes: &[u8]) -> Result<String, ProtocolError> {
    if bytes.is_empty() || bytes.len() > SESSION_INFO_MAX_BYTES {
        return Err(ProtocolError::InvalidFrame(
            "session-info name length out of bounds".into(),
        ));
    }
    let name = std::str::from_utf8(bytes)
        .map_err(|_| ProtocolError::InvalidFrame("session-info name is not UTF-8".into()))?;
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(ProtocolError::InvalidFrame(
            "session-info name is not displayable".into(),
        ));
    }
    Ok(name.to_string())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoFrame {
    pub seq: u64,
    pub timestamp_us: u64,
    pub codec: u8,
    pub is_keyframe: bool,
    pub width: u32,
    pub height: u32,
    pub data: Ciphertext,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub frame_type: FrameType,
    pub seq: u64,
    pub timestamp_us: u64,
    pub stream_id: u32,
    pub payload: FramePayload,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FramePayload {
    Video(VideoFrame),
    Control(ControlEvent),
    /// USB device→desktop sealed `AudioFrame::encode()` bytes (ticket #87).
    Audio(Ciphertext),
    /// USB device→desktop sealed `CapabilityNegotiation::encode()` bytes
    /// (ticket #87): the honest audio-capture availability report.
    Capabilities(Ciphertext),
    /// USB device→desktop sealed `VideoCapabilities::encode()` bytes (#101).
    VideoCapabilities(Ciphertext),
    /// USB device→desktop sealed discovery fingerprint bytes (#101).
    DeviceIdentity(Ciphertext),
}
