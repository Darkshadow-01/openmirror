// Frame types: VideoFrame, AudioFrame (Phase 9), ControlEvent, Heartbeat, Error, Handshake.

use crate::crypto::aead::Ciphertext;
use crate::error::CryptoError;
use crate::protocol::control::ControlEvent;
use crate::protocol::handshake::HandshakePayload;
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameType {
    Handshake = 0x01,
    VideoFrame = 0x02,
    ControlEvent = 0x03,
    Heartbeat = 0x04,
    Error = 0x05,
    AudioFrame = 0x06,
}

impl TryFrom<u8> for FrameType {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, CryptoError> {
        match value {
            0x01 => Ok(FrameType::Handshake),
            0x02 => Ok(FrameType::VideoFrame),
            0x03 => Ok(FrameType::ControlEvent),
            0x04 => Ok(FrameType::Heartbeat),
            0x05 => Ok(FrameType::Error),
            0x06 => Ok(FrameType::AudioFrame),
            _ => Err(CryptoError::InvalidFrameType(value)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264 = 0,
    Opus = 1,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoFrame {
    pub seq: u64,
    pub timestamp_us: u64,
    pub codec: Codec,
    pub is_keyframe: bool,
    pub width: u32,
    pub height: u32,
    pub data: Ciphertext,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioFrame {
    pub seq: u64,
    pub timestamp_us: u64,
    pub codec: Codec,
    pub sample_rate: u32,
    pub channels: u16,
    pub data: Ciphertext,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub seq: u64,
    pub timestamp_us: u64,
    pub remb_bps: Option<u64>,
    pub fraction_lost: u8,
    pub cumulative_lost: u32,
    pub highest_seq: u32,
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
    Handshake(HandshakePayload),
    Video(VideoFrame),
    Audio(AudioFrame),
    Control(ControlEvent),
    Heartbeat(Heartbeat),
    Error(ErrorFrame),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorFrame {
    pub code: u32,
    pub message: String,
}
