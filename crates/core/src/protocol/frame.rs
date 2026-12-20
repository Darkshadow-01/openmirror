// Frame types: VideoFrame, ControlEvent.

use crate::crypto::aead::Ciphertext;
use crate::error::CryptoError;
use crate::protocol::control::ControlEvent;
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameType {
    VideoFrame = 0x02,
    ControlEvent = 0x03,
}

impl TryFrom<u8> for FrameType {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, CryptoError> {
        match value {
            0x02 => Ok(FrameType::VideoFrame),
            0x03 => Ok(FrameType::ControlEvent),
            _ => Err(CryptoError::InvalidFrameType(value)),
        }
    }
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
