// OpenMirror wire v1: length-prefixed frames over one byte stream
// (LAN TCP socket or AOA bulk pipe).
//
// [4B LE payload_len][1B frame kind][payload]

use crate::error::{ProtocolError, WireError};
use serde::{Deserialize, Serialize};

pub const MAX_FRAME_SIZE: usize = 16 * 1024 * 1024;
pub const LENGTH_PREFIX_SIZE: usize = 4;
pub const TRUST_REVOKE_VERSION: u8 = 1;

/// Encrypted payload of a `TrustRevoke` frame: one version byte.
pub fn encode_trust_revoke() -> Vec<u8> {
    vec![TRUST_REVOKE_VERSION]
}

pub fn decode_trust_revoke(payload: &[u8]) -> Result<(), ProtocolError> {
    match payload {
        [version] if *version == TRUST_REVOKE_VERSION => Ok(()),
        [version] => Err(ProtocolError::UnsupportedVersion(*version)),
        _ => Err(ProtocolError::MalformedFrame(
            "invalid trust revoke payload".into(),
        )),
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Pairing = 0x01,
    Video = 0x02,
    Control = 0x03,
    ControlAck = 0x04,
    Heartbeat = 0x05,
    Handshake = 0x06,
    Capability = 0x07,
    VideoFeedback = 0x08,
    TrustRevoke = 0x09,
    Notification = 0x0A,
}

impl TryFrom<u8> for FrameKind {
    type Error = WireError;

    fn try_from(value: u8) -> Result<Self, WireError> {
        match value {
            0x01 => Ok(Self::Pairing),
            0x02 => Ok(Self::Video),
            0x03 => Ok(Self::Control),
            0x04 => Ok(Self::ControlAck),
            0x05 => Ok(Self::Heartbeat),
            0x06 => Ok(Self::Handshake),
            0x07 => Ok(Self::Capability),
            0x08 => Ok(Self::VideoFeedback),
            0x09 => Ok(Self::TrustRevoke),
            0x0A => Ok(Self::Notification),
            other => Err(WireError::InvalidFrameType(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameKind,
    pub payload: Vec<u8>,
}

pub fn encode_frame(frame: &Frame) -> Result<Vec<u8>, WireError> {
    if frame.payload.len() > MAX_FRAME_SIZE {
        return Err(WireError::FrameTooLarge(frame.payload.len()));
    }
    let mut out = Vec::with_capacity(LENGTH_PREFIX_SIZE + 1 + frame.payload.len());
    out.extend_from_slice(&(frame.payload.len() as u32).to_le_bytes());
    out.push(frame.kind as u8);
    out.extend_from_slice(&frame.payload);
    Ok(out)
}

#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    pub fn try_decode(&mut self) -> Result<Option<Frame>, WireError> {
        if self.buf.len() < LENGTH_PREFIX_SIZE {
            return Ok(None);
        }
        let payload_len = u32::from_le_bytes(self.buf[..4].try_into().unwrap()) as usize;
        if payload_len > MAX_FRAME_SIZE {
            return Err(WireError::FrameTooLarge(payload_len));
        }
        let total = LENGTH_PREFIX_SIZE + 1 + payload_len;
        if self.buf.len() < total {
            return Ok(None);
        }
        let kind = FrameKind::try_from(self.buf[LENGTH_PREFIX_SIZE])?;
        let payload = self.buf[LENGTH_PREFIX_SIZE + 1..total].to_vec();
        self.buf.drain(..total);
        Ok(Some(Frame { kind, payload }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchAction {
    Down,
    Up,
    Move,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TouchEvent {
    pub pointer_id: i32,
    pub action: TouchAction,
    /// Normalized 0.0..=1.0 device coordinates.
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    Down,
    Up,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    pub keycode: u32,
    pub action: KeyAction,
    pub character: Option<char>,
    pub modifiers: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScrollEvent {
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavAction {
    Home,
    Back,
    Recents,
    Notifications,
    QuickSettings,
    Lock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlEvent {
    Touch(TouchEvent),
    Key(KeyEvent),
    Scroll(ScrollEvent),
    Nav(NavAction),
    Rotate(u16),
    VolumeUp,
    VolumeDown,
}

pub fn encode_control(event: &ControlEvent) -> Result<Vec<u8>, WireError> {
    bincode::serialize(event).map_err(|e| WireError::Serialization(e.to_string()))
}

pub fn decode_control(payload: &[u8]) -> Result<ControlEvent, WireError> {
    bincode::deserialize(payload).map_err(|e| WireError::Serialization(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip_partial_feed() {
        let frame = Frame {
            kind: FrameKind::Video,
            payload: vec![1, 2, 3, 4, 5],
        };
        let encoded = encode_frame(&frame).unwrap();
        let mut decoder = FrameDecoder::new();
        decoder.feed(&encoded[..3]);
        assert_eq!(decoder.try_decode().unwrap(), None);
        decoder.feed(&encoded[3..]);
        assert_eq!(decoder.try_decode().unwrap(), Some(frame));
        assert_eq!(decoder.try_decode().unwrap(), None);
    }

    #[test]
    fn rejects_oversized_frame() {
        let mut bytes = ((MAX_FRAME_SIZE + 1) as u32).to_le_bytes().to_vec();
        bytes.push(FrameKind::Video as u8);
        let mut decoder = FrameDecoder::new();
        decoder.feed(&bytes);
        assert!(matches!(
            decoder.try_decode(),
            Err(WireError::FrameTooLarge(_))
        ));
    }

    #[test]
    fn control_event_round_trip() {
        let event = ControlEvent::Touch(TouchEvent {
            pointer_id: 0,
            action: TouchAction::Down,
            x: 0.5,
            y: 0.25,
        });
        let payload = encode_control(&event).unwrap();
        assert_eq!(decode_control(&payload).unwrap(), event);
    }
}
