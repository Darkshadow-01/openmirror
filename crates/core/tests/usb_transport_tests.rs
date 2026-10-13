// Integration tests for USB transport with mock ADB connection.

use openmirror_core::crypto::aead::Ciphertext;
use openmirror_core::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::FrameDecoder;

fn encode_frame(frame: &Frame) -> Vec<u8> {
    let payload = bincode::serialize(frame).unwrap();
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(&payload);
    buf
}

fn decode_frame(data: &[u8]) -> Frame {
    let mut d = FrameDecoder::new();
    d.feed(data);
    d.try_decode().unwrap().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Mock ADB server that echoes frames back.
    async fn mock_adb_server(port: u16) {
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();

        let mut buf = [0u8; 65536];
        loop {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            stream.write_all(&buf[..n]).await.unwrap();
        }
    }

    #[tokio::test]
    async fn test_video_frame_roundtrip() {
        let port = 15550;
        tokio::spawn(mock_adb_server(port));

        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();

        let frame = Frame {
            frame_type: FrameType::VideoFrame,
            seq: 1,
            timestamp_us: 12345,
            stream_id: 1,
            payload: FramePayload::Video(VideoFrame {
                seq: 1,
                timestamp_us: 12345,
                codec: 0,
                is_keyframe: true,
                width: 1920,
                height: 1080,
                data: Ciphertext {
                    data: vec![1, 2, 3],
                    tag: [0u8; 16],
                },
            }),
        };

        let encoded = encode_frame(&frame);
        stream.write_all(&encoded).await.unwrap();

        let mut buf = [0u8; 65536];
        let n = stream.read(&mut buf).await.unwrap();

        let decoded = decode_frame(&buf[..n]);
        assert_eq!(decoded.frame_type, FrameType::VideoFrame);
        assert_eq!(decoded.seq, 1);
    }

    #[test]
    fn test_video_frame_encoding() {
        let frame = Frame {
            frame_type: FrameType::VideoFrame,
            seq: 1,
            timestamp_us: 12345,
            stream_id: 0,
            payload: FramePayload::Video(VideoFrame {
                seq: 1,
                timestamp_us: 12345,
                codec: 0,
                is_keyframe: true,
                width: 1920,
                height: 1080,
                data: Ciphertext {
                    data: vec![1, 2, 3],
                    tag: [0u8; 16],
                },
            }),
        };

        let encoded = encode_frame(&frame);
        assert!(encoded.len() > 4);
    }
}
