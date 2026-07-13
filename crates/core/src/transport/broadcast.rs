use bytes::{Buf, BytesMut};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

use crate::crypto::aead::Ciphertext;
use crate::error::TransportError;
use crate::protocol::frame::{Codec, Frame, FramePayload, FrameType, VideoFrame};

/// iOS broadcast extension frame header size: 1 byte keyframe + 4 bytes BE length
const BROADCAST_HEADER_SIZE: usize = 5;
const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;

/// Parse one broadcast extension frame from a byte buffer.
/// Format: [1B isKeyFrame][4B BE payload length][H.264 NAL data]
/// Returns the frame and bytes consumed, or None if more data is needed.
pub fn parse_broadcast_frame(
    buf: &[u8],
    seq: u64,
    timestamp_us: u64,
) -> Result<Option<(Frame, usize)>, TransportError> {
    if buf.len() < BROADCAST_HEADER_SIZE {
        return Ok(None);
    }

    let is_keyframe = buf[0] != 0;
    let payload_len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;

    if payload_len > MAX_FRAME_SIZE {
        return Err(TransportError::Connection(format!(
            "broadcast frame too large: {payload_len} bytes"
        )));
    }

    let total_len = BROADCAST_HEADER_SIZE + payload_len;
    if buf.len() < total_len {
        return Ok(None);
    }

    let nal_data = buf[BROADCAST_HEADER_SIZE..total_len].to_vec();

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
            width: 0, // Will be filled by decoder
            height: 0,
            data: ciphertext,
        }),
    };

    Ok(Some((frame, total_len)))
}

/// Streaming reader for iOS broadcast extension frames.
/// Connects to the iOS device's service port and reads frames.
///
/// Note: Frame width/height are set to 0. Callers must not rely on these fields;
/// dimensions should be extracted from the H.264 SPS NAL by the decoder.
pub struct BroadcastFrameReader {
    stream: TcpStream,
    buf: BytesMut,
    seq: u64,
}

impl BroadcastFrameReader {
    /// Connect to an iOS device's broadcast service via ADB port-forward or direct TCP.
    pub async fn connect(port: u16) -> Result<Self, TransportError> {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| TransportError::Connection(format!("broadcast connect: {e}")))?;

        Ok(Self {
            stream,
            buf: BytesMut::with_capacity(8192),
            seq: 0,
        })
    }

    /// Read the next frame from the broadcast extension.
    pub async fn read_frame(&mut self) -> Result<Frame, TransportError> {
        let timestamp_us = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;

        loop {
            if let Some((frame, consumed)) =
                parse_broadcast_frame(&self.buf, self.seq, timestamp_us)?
            {
                self.buf.advance(consumed);
                self.seq += 1;
                return Ok(frame);
            }

            let mut chunk = [0u8; 8192];
            let n = self
                .stream
                .read(&mut chunk)
                .await
                .map_err(|e| TransportError::Connection(format!("broadcast read: {e}")))?;

            if n == 0 {
                return Err(TransportError::Connection(
                    "broadcast connection closed".into(),
                ));
            }

            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_broadcast_frame(keyframe: bool, nal: &[u8]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(BROADCAST_HEADER_SIZE + nal.len());
        buf.push(keyframe as u8);
        buf.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        buf.extend_from_slice(nal);
        buf
    }

    #[test]
    fn test_parse_broadcast_frame() {
        let nal = b"\x00\x00\x00\x01\x67\x42\x00\x1e\x99\xa0\x0b\x34\x20";
        let raw = make_broadcast_frame(true, nal);
        let (frame, consumed) = parse_broadcast_frame(&raw, 1, 1000).unwrap().unwrap();

        assert_eq!(consumed, raw.len());
        assert_eq!(frame.seq, 1);
        assert_eq!(frame.frame_type, FrameType::VideoFrame);

        if let FramePayload::Video(vf) = &frame.payload {
            assert!(vf.is_keyframe);
            assert_eq!(vf.codec, Codec::H264);
            assert_eq!(vf.data.data, nal);
        } else {
            panic!("expected VideoFrame");
        }
    }

    #[test]
    fn test_parse_broadcast_frame_non_keyframe() {
        let nal = b"\x00\x00\x00\x01\x41\x9a\x20\x2c\x6d\xc0";
        let raw = make_broadcast_frame(false, nal);
        let (frame, _) = parse_broadcast_frame(&raw, 2, 2000).unwrap().unwrap();

        if let FramePayload::Video(vf) = &frame.payload {
            assert!(!vf.is_keyframe);
        } else {
            panic!("expected VideoFrame");
        }
    }

    #[test]
    fn test_incomplete_broadcast_frame() {
        let nal = b"\x00\x00\x00\x01\x67";
        let raw = make_broadcast_frame(true, nal);
        let result = parse_broadcast_frame(&raw[..3], 1, 1000);
        assert!(result.unwrap().is_none());
    }

    #[test]
    fn test_broadcast_frame_too_large() {
        let mut raw = make_broadcast_frame(true, &[0u8; 10]);
        raw[1..5].copy_from_slice(&(MAX_FRAME_SIZE as u32 + 1).to_be_bytes());
        assert!(parse_broadcast_frame(&raw, 1, 1000).is_err());
    }
}
