use crate::crypto::aead::Ciphertext;
use crate::protocol::frame::{Codec, Frame, FramePayload, FrameType, VideoFrame};
use bytes::{Buf, BytesMut};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

const HEADER_SIZE: usize = 29;
const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct RawVideoError(pub String);

impl From<std::io::Error> for RawVideoError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

impl std::fmt::Display for RawVideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "raw video: {}", self.0)
    }
}

impl std::error::Error for RawVideoError {}

/// Parse one frame from a byte buffer. Returns the frame and bytes consumed,
/// or None if more data is needed.
pub fn parse_raw_frame(buf: &[u8]) -> Result<Option<(Frame, usize)>, RawVideoError> {
    if buf.len() < HEADER_SIZE {
        return Ok(None);
    }
    let total_len = (&buf[..4]).get_u32_le() as usize;
    if total_len > MAX_FRAME_SIZE {
        return Err(RawVideoError(format!("frame too large: {total_len} bytes")));
    }
    if buf.len() < total_len {
        return Ok(None);
    }
    let seq = (&buf[4..8]).get_u32_le() as u64;
    let timestamp_us = (&buf[8..16]).get_u64_le();
    let width = (&buf[16..20]).get_u32_le();
    let height = (&buf[20..24]).get_u32_le();
    let is_keyframe = buf[24] != 0;
    let nal_len = (&buf[25..29]).get_u32_le() as usize;
    let data_end = HEADER_SIZE + nal_len;
    if data_end > total_len {
        return Err(RawVideoError(format!(
            "NAL data exceeds frame: {nal_len} > {}",
            total_len - HEADER_SIZE
        )));
    }
    let nal_data = buf[HEADER_SIZE..data_end].to_vec();

    let ciphertext = Ciphertext {
        data: nal_data,
        tag: [0u8; 16],
    };

    let frame = Frame {
        frame_type: FrameType::VideoFrame,
        seq,
        timestamp_us,
        stream_id: 1,
        payload: FramePayload::Video(VideoFrame {
            seq,
            timestamp_us,
            codec: Codec::H264,
            is_keyframe,
            width,
            height,
            data: ciphertext,
        }),
    };
    Ok(Some((frame, total_len)))
}

/// Streaming reader that parses raw video frames from an ADB-forwarded TCP connection.
pub struct RawVideoStream {
    stream: TcpStream,
    buf: BytesMut,
}

impl RawVideoStream {
    pub async fn connect(port: u16) -> Result<Self, RawVideoError> {
        let stream = TcpStream::connect(("127.0.0.1", port)).await?;
        Ok(Self {
            stream,
            buf: BytesMut::with_capacity(8192),
        })
    }

    pub async fn read_frame(&mut self) -> Result<Frame, RawVideoError> {
        loop {
            if let Some((frame, consumed)) = parse_raw_frame(&self.buf)? {
                self.buf.advance(consumed);
                return Ok(frame);
            }
            let mut chunk = [0u8; 8192];
            let n = self.stream.read(&mut chunk).await?;
            if n == 0 {
                return Err(RawVideoError("connection closed".into()));
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raw_frame(seq: u32, keyframe: bool, nal: &[u8]) -> Vec<u8> {
        let total_len = HEADER_SIZE + nal.len();
        let mut buf = Vec::with_capacity(total_len);
        buf.extend_from_slice(&(total_len as u32).to_le_bytes());
        buf.extend_from_slice(&seq.to_le_bytes());
        buf.extend_from_slice(&1000u64.to_le_bytes());
        buf.extend_from_slice(&1920u32.to_le_bytes());
        buf.extend_from_slice(&1080u32.to_le_bytes());
        buf.push(keyframe as u8);
        buf.extend_from_slice(&(nal.len() as u32).to_le_bytes());
        buf.extend_from_slice(nal);
        buf
    }

    #[test]
    fn test_parse_valid_frame() {
        let nal = b"\x00\x00\x00\x01\x67\x42\x00\x1e\x99\xa0\x0b\x34\x20";
        let raw = make_raw_frame(1, true, nal);
        let (frame, consumed) = parse_raw_frame(&raw).unwrap().unwrap();
        assert_eq!(consumed, raw.len());
        assert_eq!(frame.seq, 1);
        assert_eq!(frame.frame_type, FrameType::VideoFrame);
        if let FramePayload::Video(vf) = &frame.payload {
            assert!(vf.is_keyframe);
            assert_eq!(vf.width, 1920);
            assert_eq!(vf.height, 1080);
            assert_eq!(vf.data.data, nal);
        } else {
            panic!("expected VideoFrame");
        }
    }

    #[test]
    fn test_incomplete_frame_returns_none() {
        let raw = make_raw_frame(1, false, &[0u8; 100]);
        let result = parse_raw_frame(&raw[..10]);
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn test_frame_too_large() {
        let mut raw = make_raw_frame(1, false, &[0u8; 10]);
        raw[..4].copy_from_slice(&((MAX_FRAME_SIZE + 1) as u32).to_le_bytes());
        assert!(parse_raw_frame(&raw).is_err());
    }

    #[test]
    fn test_missing_nal_data() {
        let mut raw = make_raw_frame(1, false, &[0u8; 10]);
        let large_nal = 9999u32;
        raw[25..29].copy_from_slice(&large_nal.to_le_bytes());
        assert!(parse_raw_frame(&raw).is_err());
    }
}
