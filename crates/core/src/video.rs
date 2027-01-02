// Video wire format v1: capability JSON and binary H.264 packet envelope.
// See docs/protocol-v1.md ("Video frames and capability handshake").

use serde::{Deserialize, Serialize};

use crate::error::ProtocolError;

pub const VIDEO_PACKET_VERSION: u8 = 1;
pub const VIDEO_PACKET_HEADER_SIZE: usize = 24;
pub const VIDEO_CAPABILITY_VERSION: u8 = 1;
pub const VIDEO_FEEDBACK_VERSION: u8 = 1;
pub const VIDEO_FEEDBACK_PACKET_SIZE: usize = 12;
pub const START_ENCODE_BIT_RATE: u32 = 2_000_000;
pub const MIN_ENCODE_BIT_RATE: u32 = 400_000;
pub const MAX_ENCODE_BIT_RATE: u32 = 6_000_000;
pub const BITRATE_RECOVERY_STEP: u32 = 200_000;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoFeedback {
    pub pressure: bool,
    pub dropped_frames: u32,
    pub decode_errors: u32,
}

impl VideoFeedback {
    pub fn healthy() -> Self {
        Self {
            pressure: false,
            dropped_frames: 0,
            decode_errors: 0,
        }
    }

    pub fn is_congested(&self) -> bool {
        self.pressure || self.dropped_frames > 0 || self.decode_errors > 0
    }
}

pub fn encode_video_feedback(feedback: &VideoFeedback) -> Vec<u8> {
    let mut out = Vec::with_capacity(VIDEO_FEEDBACK_PACKET_SIZE);
    out.push(VIDEO_FEEDBACK_VERSION);
    out.push(u8::from(feedback.pressure));
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&feedback.dropped_frames.to_le_bytes());
    out.extend_from_slice(&feedback.decode_errors.to_le_bytes());
    out
}

pub fn decode_video_feedback(payload: &[u8]) -> Result<VideoFeedback, ProtocolError> {
    if payload.len() != VIDEO_FEEDBACK_PACKET_SIZE {
        return Err(ProtocolError::MalformedFrame(
            "video feedback packet must be 12 bytes".into(),
        ));
    }
    if payload[0] != VIDEO_FEEDBACK_VERSION {
        return Err(ProtocolError::UnsupportedVersion(payload[0]));
    }
    let pressure = match payload[1] {
        0 => false,
        1 => true,
        other => {
            return Err(ProtocolError::InvalidPayload(format!(
                "invalid video feedback pressure: {other}"
            )))
        }
    };
    if u16::from_le_bytes([payload[2], payload[3]]) != 0 {
        return Err(ProtocolError::InvalidPayload(
            "video feedback reserved bytes must be zero".into(),
        ));
    }
    let dropped_frames = u32::from_le_bytes(payload[4..8].try_into().unwrap());
    let decode_errors = u32::from_le_bytes(payload[8..12].try_into().unwrap());
    Ok(VideoFeedback {
        pressure,
        dropped_frames,
        decode_errors,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitrateDecision {
    pub bitrate_bps: u32,
    pub request_keyframe: bool,
}

pub struct AdaptiveBitrateController {
    bitrate_bps: u32,
    min_bps: u32,
    max_bps: u32,
}

impl Default for AdaptiveBitrateController {
    fn default() -> Self {
        Self {
            bitrate_bps: START_ENCODE_BIT_RATE,
            min_bps: MIN_ENCODE_BIT_RATE,
            max_bps: MAX_ENCODE_BIT_RATE,
        }
    }
}

impl AdaptiveBitrateController {
    pub fn current(&self) -> u32 {
        self.bitrate_bps
    }

    pub fn on_feedback(&mut self, feedback: &VideoFeedback) -> BitrateDecision {
        self.on_pressure(feedback.is_congested())
    }

    pub fn on_pressure(&mut self, pressure: bool) -> BitrateDecision {
        if pressure {
            self.bitrate_bps = self
                .bitrate_bps
                .saturating_mul(3)
                .checked_div(4)
                .unwrap_or(0)
                .max(self.min_bps);
        } else {
            self.bitrate_bps = self
                .bitrate_bps
                .saturating_add(BITRATE_RECOVERY_STEP)
                .min(self.max_bps);
        }
        BitrateDecision {
            bitrate_bps: self.bitrate_bps,
            request_keyframe: pressure,
        }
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
    fn video_feedback_round_trip_and_validation() {
        let feedback = VideoFeedback {
            pressure: true,
            dropped_frames: 3,
            decode_errors: 1,
        };
        let encoded = encode_video_feedback(&feedback);
        assert_eq!(encoded.len(), VIDEO_FEEDBACK_PACKET_SIZE);
        assert_eq!(hex::encode(&encoded), "010100000300000001000000");
        assert_eq!(decode_video_feedback(&encoded).unwrap(), feedback);
        assert_eq!(
            decode_video_feedback(&encode_video_feedback(&VideoFeedback::healthy())).unwrap(),
            VideoFeedback::healthy()
        );

        let mut bad_version = encoded.clone();
        bad_version[0] = 2;
        assert!(decode_video_feedback(&bad_version).is_err());
        let mut bad_pressure = encoded.clone();
        bad_pressure[1] = 2;
        assert!(decode_video_feedback(&bad_pressure).is_err());
        let mut bad_reserved = encoded.clone();
        bad_reserved[2] = 1;
        assert!(decode_video_feedback(&bad_reserved).is_err());
        assert!(decode_video_feedback(&encoded[..encoded.len() - 1]).is_err());
        assert!(decode_video_feedback(&[]).is_err());
    }

    #[test]
    fn adaptive_bitrate_controller_steps_down_and_recovers_within_bounds() {
        let mut controller = AdaptiveBitrateController::default();
        assert_eq!(controller.current(), START_ENCODE_BIT_RATE);
        let down = controller.on_feedback(&VideoFeedback {
            pressure: true,
            dropped_frames: 1,
            decode_errors: 0,
        });
        assert_eq!(down.bitrate_bps, 1_500_000);
        assert!(down.request_keyframe);

        let mut floor = AdaptiveBitrateController::default();
        for _ in 0..32 {
            let decision = floor.on_feedback(&VideoFeedback {
                pressure: true,
                dropped_frames: 0,
                decode_errors: 1,
            });
            assert!(decision.request_keyframe);
            assert!(decision.bitrate_bps >= MIN_ENCODE_BIT_RATE);
            assert_eq!(floor.current(), decision.bitrate_bps);
        }
        assert_eq!(floor.current(), MIN_ENCODE_BIT_RATE);

        let up = floor.on_feedback(&VideoFeedback::healthy());
        assert_eq!(up.bitrate_bps, MIN_ENCODE_BIT_RATE + BITRATE_RECOVERY_STEP);
        assert!(!up.request_keyframe);
        for _ in 0..64 {
            let decision = floor.on_feedback(&VideoFeedback::healthy());
            assert!(decision.bitrate_bps <= MAX_ENCODE_BIT_RATE);
        }
        assert_eq!(floor.current(), MAX_ENCODE_BIT_RATE);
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
