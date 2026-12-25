// Length-prefixed framing encoder/decoder.
//
// Wire format:
//   [4 bytes LE: payload length (N)]
//   [N bytes: bincode-serialized Frame]

use crate::error::ProtocolError;
use crate::protocol::control::preflight_control_event;
use crate::protocol::frame::Frame;
use bytes::{Buf, BytesMut};

pub const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;
pub const MAX_BUFFER_SIZE: usize = MAX_FRAME_SIZE * 2; // 8MB cap
pub const LENGTH_PREFIX_SIZE: usize = 4;

/// Stream decoder that accumulates data from an async reader.
pub struct FrameDecoder {
    buf: BytesMut,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::with_capacity(8192),
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        if self.buf.len() + data.len() > MAX_BUFFER_SIZE {
            tracing::warn!(
                "[frame_codec] buffer exceeded {} bytes ({}+{}), clearing",
                MAX_BUFFER_SIZE,
                self.buf.len(),
                data.len()
            );
            self.buf.clear();
        }
        self.buf.extend_from_slice(data);
    }

    pub fn try_decode(&mut self) -> Result<Option<Frame>, ProtocolError> {
        if self.buf.len() < LENGTH_PREFIX_SIZE {
            return Ok(None);
        }
        let payload_len = (&self.buf[..LENGTH_PREFIX_SIZE]).get_u32_le() as usize;
        if payload_len > MAX_FRAME_SIZE {
            return Err(ProtocolError::FrameTooLarge(payload_len));
        }
        let total = LENGTH_PREFIX_SIZE + payload_len;
        if self.buf.len() < total {
            return Ok(None);
        }
        self.buf.advance(LENGTH_PREFIX_SIZE);
        let payload = self.buf.split_to(payload_len);
        preflight_frame_bincode(&payload)?;
        let frame: Frame = bincode::deserialize(&payload)
            .map_err(|e| ProtocolError::InvalidFrame(e.to_string()))?;
        Ok(Some(frame))
    }

    pub fn buffered(&self) -> usize {
        self.buf.len()
    }
    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// Allocation-free preflight of bincode-serialized `Frame` bytes before
/// `bincode::deserialize`. Rejects hostile length prefixes (especially the
/// appended ControlEvent variant 5 clipboard string) before serde allocates.
fn preflight_frame_bincode(bytes: &[u8]) -> Result<(), ProtocolError> {
    fn read_u32(bytes: &[u8], off: &mut usize) -> Result<u32, ProtocolError> {
        if bytes.len().saturating_sub(*off) < 4 {
            return Err(ProtocolError::InvalidFrame("truncated frame".into()));
        }
        let value = u32::from_le_bytes(bytes[*off..*off + 4].try_into().unwrap());
        *off += 4;
        Ok(value)
    }
    fn read_u64(bytes: &[u8], off: &mut usize) -> Result<u64, ProtocolError> {
        if bytes.len().saturating_sub(*off) < 8 {
            return Err(ProtocolError::InvalidFrame("truncated frame".into()));
        }
        let value = u64::from_le_bytes(bytes[*off..*off + 8].try_into().unwrap());
        *off += 8;
        Ok(value)
    }
    fn skip(bytes: &[u8], off: &mut usize, n: usize) -> Result<(), ProtocolError> {
        if bytes.len().saturating_sub(*off) < n {
            return Err(ProtocolError::InvalidFrame("truncated frame".into()));
        }
        *off += n;
        Ok(())
    }

    let mut off = 0usize;
    let frame_type = read_u32(bytes, &mut off)?;
    read_u64(bytes, &mut off)?; // seq
    read_u64(bytes, &mut off)?; // timestamp_us
    read_u32(bytes, &mut off)?; // stream_id
    let payload_variant = read_u32(bytes, &mut off)?;

    match (frame_type, payload_variant) {
        (0, 0) => {
            // VideoFrame { seq, timestamp_us, codec, is_keyframe, width,
            // height, data: Ciphertext { data: Vec<u8>, tag: [u8; 16] } }
            skip(bytes, &mut off, 8 + 8 + 1)?; // seq, ts, codec
            let keyframe = bytes
                .get(off)
                .copied()
                .ok_or_else(|| ProtocolError::InvalidFrame("truncated frame".into()))?;
            if keyframe > 1 {
                return Err(ProtocolError::InvalidFrame("invalid bool".into()));
            }
            off += 1;
            skip(bytes, &mut off, 4 + 4)?; // width, height
            let data_len = read_u64(bytes, &mut off)?;
            let available = bytes.len() - off;
            if data_len > MAX_FRAME_SIZE as u64 || data_len > available as u64 {
                return Err(ProtocolError::InvalidFrame(
                    "ciphertext data length out of bounds".into(),
                ));
            }
            let data_len = data_len as usize;
            skip(bytes, &mut off, data_len + 16)?;
        }
        (1, 1) => {
            let consumed = preflight_control_event(&bytes[off..])?;
            off += consumed;
        }
        // Ticket #87 USB audio (AudioFrame, declaration index 3) and the
        // honest capability report (CapabilityNegotiation, index 10). Both
        // carry one sealed `Ciphertext`: u64 data length + data + 16B tag.
        (3, 2) | (10, 3) | (13, 4) | (14, 5) => {
            let data_len = read_u64(bytes, &mut off)?;
            let available = bytes.len() - off;
            if data_len > MAX_FRAME_SIZE as u64 || data_len > available as u64 {
                return Err(ProtocolError::InvalidFrame(
                    "ciphertext data length out of bounds".into(),
                ));
            }
            skip(bytes, &mut off, data_len as usize + 16)?;
        }
        _ => {
            return Err(ProtocolError::InvalidFrame(
                "unknown frame type or payload variant".into(),
            ))
        }
    }
    if off != bytes.len() {
        return Err(ProtocolError::InvalidFrame(
            "trailing bytes after frame".into(),
        ));
    }
    Ok(())
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::aead::Ciphertext;
    use crate::protocol::frame::*;

    fn encode_frame(frame: &Frame) -> Vec<u8> {
        let payload = bincode::serialize(frame).unwrap();
        let mut buf = Vec::with_capacity(4 + payload.len());
        buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buf.extend_from_slice(&payload);
        buf
    }

    fn test_frame() -> Frame {
        Frame {
            frame_type: FrameType::VideoFrame,
            seq: 1,
            timestamp_us: 33_333,
            stream_id: 1,
            payload: FramePayload::Video(VideoFrame {
                seq: 1,
                timestamp_us: 33_333,
                codec: 0,
                is_keyframe: false,
                width: 1920,
                height: 1080,
                data: Ciphertext {
                    data: vec![0u8; 100],
                    tag: [0u8; 16],
                },
            }),
        }
    }

    fn video_frame(seq: u64) -> Frame {
        Frame {
            frame_type: FrameType::VideoFrame,
            seq,
            timestamp_us: seq * 33_333,
            stream_id: 1,
            payload: FramePayload::Video(VideoFrame {
                seq,
                timestamp_us: seq * 33_333,
                codec: 0,
                is_keyframe: seq.is_multiple_of(30),
                width: 1920,
                height: 1080,
                data: Ciphertext {
                    data: vec![0u8; 100],
                    tag: [0u8; 16],
                },
            }),
        }
    }

    fn decode(data: &[u8]) -> Frame {
        let mut d = FrameDecoder::new();
        d.feed(data);
        d.try_decode().unwrap().unwrap()
    }

    fn audio_frame(seq: u64) -> Frame {
        Frame {
            frame_type: FrameType::AudioFrame,
            seq,
            timestamp_us: seq * 20_000,
            stream_id: 2,
            payload: FramePayload::Audio(Ciphertext {
                data: vec![0x4F, 0x70, 0x75, 0x73],
                tag: [0x11; 16],
            }),
        }
    }

    fn capabilities_frame() -> Frame {
        Frame {
            frame_type: FrameType::CapabilityNegotiation,
            seq: 0,
            timestamp_us: 0,
            stream_id: 0,
            payload: FramePayload::Capabilities(Ciphertext {
                data: vec![0xCA, 0xC5, 0x01],
                tag: [0x22; 16],
            }),
        }
    }

    #[test]
    fn test_round_trip_audio_and_capabilities() {
        for frame in [audio_frame(7), capabilities_frame()] {
            let encoded = encode_frame(&frame);
            assert_eq!(decode(&encoded), frame);
        }
    }

    #[test]
    fn test_preflight_rejects_oversized_audio_ciphertext() {
        // [4B len][4B frame_type][8B seq][8B ts][4B stream][4B variant][8B len]
        let mut encoded = encode_frame(&audio_frame(7));
        encoded[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
        let mut d = FrameDecoder::new();
        d.feed(&encoded);
        assert!(d.try_decode().is_err());
    }

    #[test]
    fn test_round_trip() {
        let f = test_frame();
        let encoded = encode_frame(&f);
        assert_eq!(decode(&encoded), f);
    }

    #[test]
    fn test_round_trip_video() {
        for seq in [0, 1, 29, 30, 1000] {
            let f = video_frame(seq);
            let encoded = encode_frame(&f);
            assert_eq!(decode(&encoded), f);
        }
    }

    #[test]
    fn test_decode_incomplete() {
        let encoded = encode_frame(&test_frame());
        let mut d = FrameDecoder::new();
        d.feed(&encoded[..4]);
        assert_eq!(d.try_decode().unwrap(), None);
        d.feed(&encoded[4..]);
        assert!(d.try_decode().unwrap().is_some());
    }

    #[test]
    fn test_frame_too_large() {
        let mut d = FrameDecoder::new();
        d.feed(&(MAX_FRAME_SIZE as u32 + 1).to_le_bytes());
        assert!(d.try_decode().is_err());
    }

    #[test]
    fn test_decoder_accumulates() {
        let f1 = video_frame(1);
        let f2 = video_frame(2);
        let encoded1 = encode_frame(&f1);
        let encoded2 = encode_frame(&f2);

        let mut d = FrameDecoder::new();
        d.feed(&encoded1[..10]);
        assert_eq!(d.try_decode().unwrap(), None);
        d.feed(&encoded1[10..]);
        assert_eq!(d.try_decode().unwrap().unwrap(), f1);

        d.feed(encoded2.as_slice());
        assert_eq!(d.try_decode().unwrap().unwrap(), f2);
    }

    #[test]
    fn test_encode_max_valid() {
        let mut d = FrameDecoder::new();
        d.feed(&(MAX_FRAME_SIZE as u32).to_le_bytes());
        assert_eq!(d.try_decode().unwrap(), None);
    }
}
