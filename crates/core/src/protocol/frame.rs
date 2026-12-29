// Typed view over the canonical raw envelope frame_type constants in
// `protocol::continuity` (0x02..=0x0F). The constants are the single wire
// source of truth; `FrameType` is a convenience mapping.
//
// `FrameType` serde discriminants remain declaration-order (0, 1) for the
// existing bincode `Frame` bytes; the `repr`/TryFrom values mirror the raw
// envelope frame_type field.

use crate::crypto::aead::Ciphertext;
use crate::error::{CryptoError, ProtocolError};
use crate::protocol::continuity::{
    FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_AUDIO, FRAME_TYPE_CAPABILITY_NEGOTIATION,
    FRAME_TYPE_CONTROL_EVENT, FRAME_TYPE_FILE_CHUNK, FRAME_TYPE_FILE_HASH, FRAME_TYPE_FILE_RESUME,
    FRAME_TYPE_FILE_TRANSFER_HEADER, FRAME_TYPE_HEARTBEAT, FRAME_TYPE_NOTIFICATION,
    FRAME_TYPE_NOTIFICATION_REPLY, FRAME_TYPE_VIDEO, SESSION_INFO_FRAME_TYPE,
};
use crate::protocol::control::ControlEvent;
use serde::{Deserialize, Serialize};

/// Maximum UTF-8 byte length of a display name (1..=64 inclusive).
pub const SESSION_INFO_MAX_BYTES: usize = 64;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameType {
    VideoFrame = FRAME_TYPE_VIDEO as u8,
    ControlEvent = FRAME_TYPE_CONTROL_EVENT as u8,
    SessionInfo = SESSION_INFO_FRAME_TYPE as u8,
    AudioFrame = FRAME_TYPE_AUDIO as u8,
    Notification = FRAME_TYPE_NOTIFICATION as u8,
    NotificationReply = FRAME_TYPE_NOTIFICATION_REPLY as u8,
    FileTransferHeader = FRAME_TYPE_FILE_TRANSFER_HEADER as u8,
    FileChunk = FRAME_TYPE_FILE_CHUNK as u8,
    FileResume = FRAME_TYPE_FILE_RESUME as u8,
    FileHash = FRAME_TYPE_FILE_HASH as u8,
    CapabilityNegotiation = FRAME_TYPE_CAPABILITY_NEGOTIATION as u8,
    Heartbeat = FRAME_TYPE_HEARTBEAT as u8,
    AbrFeedback = FRAME_TYPE_ABR_FEEDBACK as u8,
}

impl TryFrom<u8> for FrameType {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, CryptoError> {
        match u32::from(value) {
            FRAME_TYPE_VIDEO => Ok(FrameType::VideoFrame),
            FRAME_TYPE_CONTROL_EVENT => Ok(FrameType::ControlEvent),
            SESSION_INFO_FRAME_TYPE => Ok(FrameType::SessionInfo),
            FRAME_TYPE_AUDIO => Ok(FrameType::AudioFrame),
            FRAME_TYPE_NOTIFICATION => Ok(FrameType::Notification),
            FRAME_TYPE_NOTIFICATION_REPLY => Ok(FrameType::NotificationReply),
            FRAME_TYPE_FILE_TRANSFER_HEADER => Ok(FrameType::FileTransferHeader),
            FRAME_TYPE_FILE_CHUNK => Ok(FrameType::FileChunk),
            FRAME_TYPE_FILE_RESUME => Ok(FrameType::FileResume),
            FRAME_TYPE_FILE_HASH => Ok(FrameType::FileHash),
            FRAME_TYPE_CAPABILITY_NEGOTIATION => Ok(FrameType::CapabilityNegotiation),
            FRAME_TYPE_HEARTBEAT => Ok(FrameType::Heartbeat),
            FRAME_TYPE_ABR_FEEDBACK => Ok(FrameType::AbrFeedback),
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
}
