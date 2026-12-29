// Video wire format v1: capability JSON and binary H.264 packet envelope.
// See docs/protocol-v1.md ("Video frames and capability handshake").

use serde::{Deserialize, Serialize};

use crate::error::ProtocolError;

pub const VIDEO_PACKET_VERSION: u8 = 1;
pub const VIDEO_PACKET_HEADER_SIZE: usize = 24;
pub const VIDEO_CAPABILITY_VERSION: u8 = 1;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoPacketType {
    /// H.264 codec configuration (SPS/PPS) in Annex-B form.
    Config = 0x01,
    /// One H.264 access unit in Annex-B form.
    Frame = 0x02,
}

impl TryFrom<u8> for VideoPacketType {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, ProtocolError> {
        match value {
            0x01 => Ok(Self::Config),
            0x02 => Ok(Self::Frame),
            other => Err(ProtocolError::InvalidPayload(format!(
                "invalid video packet type: {other}"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoPacket {
    pub packet_type: VideoPacketType,
    pub keyframe: bool,
    /// Clockwise quarter turns (0..=3).
    pub rotation_quarter_turns: u8,
    pub width: u16,
    pub height: u16,
    pub sequence: u32,
    pub timestamp_us: u64,
    /// Annex-B H.264 bytes (config: SPS/PPS; frame: one access unit).
    pub data: Vec<u8>,
}

pub fn encode_video_packet(packet: &VideoPacket) -> Result<Vec<u8>, ProtocolError> {
    if packet.rotation_quarter_turns > 3 {
        return Err(ProtocolError::InvalidPayload(
            "video rotation must be 0..=3 quarter turns".into(),
        ));
    }
    if packet.width == 0 || packet.height == 0 {
        return Err(ProtocolError::InvalidPayload(
            "video dimensions must be non-zero".into(),
        ));
    }
    let data_len = u32::try_from(packet.data.len())
        .map_err(|_| ProtocolError::FrameTooLarge(packet.data.len()))?;
    let mut out = Vec::with_capacity(VIDEO_PACKET_HEADER_SIZE + packet.data.len());
    out.push(VIDEO_PACKET_VERSION);
    out.push(packet.packet_type as u8);
    out.push(u8::from(packet.keyframe));
    out.push(packet.rotation_quarter_turns);
    out.extend_from_slice(&packet.width.to_le_bytes());
    out.extend_from_slice(&packet.height.to_le_bytes());
    out.extend_from_slice(&packet.sequence.to_le_bytes());
    out.extend_from_slice(&packet.timestamp_us.to_le_bytes());
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&packet.data);
    Ok(out)
}

pub fn decode_video_packet(payload: &[u8]) -> Result<VideoPacket, ProtocolError> {
    if payload.len() < VIDEO_PACKET_HEADER_SIZE {
        return Err(ProtocolError::MalformedFrame(
            "video packet is too short".into(),
        ));
    }
    if payload[0] != VIDEO_PACKET_VERSION {
        return Err(ProtocolError::UnsupportedVersion(payload[0]));
    }
    let packet_type = VideoPacketType::try_from(payload[1])?;
    let flags = payload[2];
    if flags & !0x01 != 0 {
        return Err(ProtocolError::InvalidPayload(format!(
            "invalid video packet flags: {flags:#04x}"
        )));
    }
    let keyframe = flags & 0x01 != 0;
    let rotation_quarter_turns = payload[3];
    if rotation_quarter_turns > 3 {
        return Err(ProtocolError::InvalidPayload(
            "video rotation must be 0..=3 quarter turns".into(),
        ));
    }
    let width = u16::from_le_bytes([payload[4], payload[5]]);
    let height = u16::from_le_bytes([payload[6], payload[7]]);
    if width == 0 || height == 0 {
        return Err(ProtocolError::InvalidPayload(
            "video dimensions must be non-zero".into(),
        ));
    }
    let sequence = u32::from_le_bytes(payload[8..12].try_into().unwrap());
    let timestamp_us = u64::from_le_bytes(payload[12..20].try_into().unwrap());
    let data_len = u32::from_le_bytes(payload[20..24].try_into().unwrap()) as usize;
    let data = &payload[VIDEO_PACKET_HEADER_SIZE..];
    if data.len() != data_len {
        return Err(ProtocolError::MalformedFrame(format!(
            "video packet length mismatch: header {data_len}, actual {}",
            data.len()
        )));
    }
    Ok(VideoPacket {
        packet_type,
        keyframe,
        rotation_quarter_turns,
        width,
        height,
        sequence,
        timestamp_us,
        data: data.to_vec(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCapabilityType {
    VideoCapability,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCapability {
    #[serde(rename = "type")]
    pub message_type: VideoCapabilityType,
    pub version: u8,
    pub codecs: Vec<String>,
    pub profiles: Vec<String>,
}

impl VideoCapability {
    pub fn host_h264_v1() -> Self {
        Self {
            message_type: VideoCapabilityType::VideoCapability,
            version: VIDEO_CAPABILITY_VERSION,
            codecs: vec!["h264".into()],
            profiles: vec!["baseline".into(), "main".into()],
        }
    }

    pub fn supports_h264(&self) -> bool {
        self.codecs.iter().any(|codec| codec == "h264")
            && self
                .profiles
                .iter()
                .any(|profile| profile == "baseline" || profile == "main")
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != VIDEO_CAPABILITY_VERSION {
            return Err(ProtocolError::UnsupportedVersion(self.version));
        }
        if self.codecs.is_empty() || self.profiles.is_empty() {
            return Err(ProtocolError::InvalidPayload(
                "video capability must list codecs and profiles".into(),
            ));
        }
        Ok(())
    }
}

pub fn encode_video_capability(capability: &VideoCapability) -> Result<Vec<u8>, ProtocolError> {
    capability.validate()?;
    Ok(serde_json::to_vec(capability)?)
}

pub fn decode_video_capability(bytes: &[u8]) -> Result<VideoCapability, ProtocolError> {
    let capability: VideoCapability = serde_json::from_slice(bytes)?;
    capability.validate()?;
    Ok(capability)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> VideoPacket {
        VideoPacket {
            packet_type: VideoPacketType::Config,
            keyframe: false,
            rotation_quarter_turns: 0,
            width: 720,
            height: 1280,
            sequence: 0,
            timestamp_us: 0,
            data: vec![0, 0, 0, 1, 0x67, 0x42],
        }
    }

    #[test]
    fn video_packet_round_trip_and_validation() {
        let packet = sample_config();
        let encoded = encode_video_packet(&packet).unwrap();
        assert_eq!(encoded.len(), VIDEO_PACKET_HEADER_SIZE + 6);
        assert_eq!(decode_video_packet(&encoded).unwrap(), packet);

        let mut bad_version = encoded.clone();
        bad_version[0] = 2;
        assert!(matches!(
            decode_video_packet(&bad_version),
            Err(ProtocolError::UnsupportedVersion(2))
        ));
        let mut bad_type = encoded.clone();
        bad_type[1] = 9;
        assert!(decode_video_packet(&bad_type).is_err());
        let mut bad_flags = encoded.clone();
        bad_flags[2] = 0x02;
        assert!(decode_video_packet(&bad_flags).is_err());
        let mut bad_rotation = encoded.clone();
        bad_rotation[3] = 4;
        assert!(decode_video_packet(&bad_rotation).is_err());
        let mut truncated = encoded.clone();
        truncated.pop();
        assert!(decode_video_packet(&truncated).is_err());
        assert!(decode_video_packet(&encoded[..10]).is_err());
    }

    #[test]
    fn video_capability_json_and_validation() {
        let capability = VideoCapability::host_h264_v1();
        let bytes = encode_video_capability(&capability).unwrap();
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            r#"{"type":"video_capability","version":1,"codecs":["h264"],"profiles":["baseline","main"]}"#
        );
        assert!(capability.supports_h264());
        assert_eq!(decode_video_capability(&bytes).unwrap(), capability);

        let unsupported = VideoCapability {
            message_type: VideoCapabilityType::VideoCapability,
            version: 2,
            codecs: vec!["h264".into()],
            profiles: vec!["baseline".into()],
        };
        assert!(encode_video_capability(&unsupported).is_err());
        let empty = VideoCapability {
            message_type: VideoCapabilityType::VideoCapability,
            version: 1,
            codecs: vec![],
            profiles: vec!["baseline".into()],
        };
        assert!(encode_video_capability(&empty).is_err());
    }
}
