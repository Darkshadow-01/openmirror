// Length-prefixed framing encoder/decoder.
//
// Wire format:
//   [4 bytes LE: payload length (N)]
//   [N bytes: bincode-serialized Frame]

use crate::error::{CryptoError, ProtocolError};
use crate::protocol::frame::Frame;
use bytes::{Buf, BytesMut};

pub const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;
pub const LENGTH_PREFIX_SIZE: usize = 4;

/// Encode a frame into wire bytes: [4B LE length][bincode Frame].
pub fn encode_frame(frame: &Frame) -> Result<Vec<u8>, CryptoError> {
    let payload =
        bincode::serialize(frame).map_err(|e| CryptoError::Serialization(e.to_string()))?;
    let mut buf = Vec::with_capacity(LENGTH_PREFIX_SIZE + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(&payload);
    Ok(buf)
}

/// Decode a frame from wire bytes.
pub fn decode_frame(bytes: &[u8]) -> Result<Frame, ProtocolError> {
    if bytes.len() < LENGTH_PREFIX_SIZE {
        return Err(ProtocolError::IncompleteFrame {
            needed: LENGTH_PREFIX_SIZE,
            available: bytes.len(),
        });
    }
    let payload_len = (&bytes[..LENGTH_PREFIX_SIZE]).get_u32_le() as usize;
    if payload_len > MAX_FRAME_SIZE {
        return Err(ProtocolError::FrameTooLarge(payload_len));
    }
    let total = LENGTH_PREFIX_SIZE + payload_len;
    if bytes.len() < total {
        return Err(ProtocolError::IncompleteFrame {
            needed: total,
            available: bytes.len(),
        });
    }
    bincode::deserialize(&bytes[LENGTH_PREFIX_SIZE..total])
        .map_err(|e| ProtocolError::InvalidFrame(e.to_string()))
}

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

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::frame::*;

    fn test_frame() -> Frame {
        Frame {
            frame_type: FrameType::Heartbeat,
            seq: 1,
            timestamp_us: 0,
            stream_id: 2,
            payload: FramePayload::Heartbeat(Heartbeat {
                seq: 1,
                timestamp_us: 0,
                remb_bps: None,
                fraction_lost: 0,
                cumulative_lost: 0,
                highest_seq: 0,
            }),
        }
    }

    fn round_trip(frame: &Frame) -> Result<Frame, Box<dyn std::error::Error>> {
        let encoded = encode_frame(frame)?;
        let decoded = decode_frame(&encoded)?;
        Ok(decoded)
    }

    #[test]
    fn test_round_trip() {
        let f = test_frame();
        assert_eq!(decode_frame(&encode_frame(&f).unwrap()).unwrap(), f);
    }

    #[test]
    fn test_decode_incomplete() {
        let encoded = encode_frame(&test_frame()).unwrap();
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
    fn test_deterministic() {
        let f = test_frame();
        assert_eq!(encode_frame(&f).unwrap(), encode_frame(&f).unwrap());
    }
}
