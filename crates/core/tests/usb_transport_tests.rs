// Integration tests for USB transport with mock ADB connection.

use openmirror_core::crypto::aead::Ciphertext;
use openmirror_core::protocol::frame::{Codec, Frame, FramePayload, FrameType, VideoFrame};
use openmirror_core::protocol::frame_codec::{decode_frame, encode_frame};
use openmirror_core::protocol::handshake::HandshakePayload;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Mock ADB server that echoes frames back.
    async fn mock_adb_server(port: u16) {
        let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();

        // Echo loop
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
    async fn test_handshake_roundtrip() {
        let port = 15550;
        tokio::spawn(mock_adb_server(port));

        // Wait for server to start
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();

        // Send handshake frame from "device"
        let handshake_frame = Frame {
            frame_type: FrameType::Handshake,
            seq: 0,
            timestamp_us: 0,
            stream_id: 0,
            payload: FramePayload::Handshake(HandshakePayload {
                version: 1,
                public_key: vec![0u8; 32],
                capabilities: 0,
                device_info: "test-device".into(),
                session_id: "test-session".into(),
            }),
        };

        // Client sends handshake, server echoes it back
        let encoded = encode_frame(&handshake_frame).unwrap();
        stream.write_all(&encoded).await.unwrap();

        // Read echo
        let mut buf = [0u8; 65536];
        let n = stream.read(&mut buf).await.unwrap();

        // Decode echoed frame
        let decoded = decode_frame(&buf[..n]).unwrap();
        assert_eq!(decoded.frame_type, FrameType::Handshake);
    }

    #[test]
    fn test_session_creation() {
        let session = openmirror_core::transport::usb::Session {
            session_id: vec![1, 2, 3, 4],
            seq_tx: 0,
            seq_rx: 0,
        };
        assert_eq!(session.session_id, vec![1, 2, 3, 4]);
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
                codec: Codec::H264,
                is_keyframe: true,
                width: 1920,
                height: 1080,
                data: Ciphertext {
                    data: vec![1, 2, 3],
                    tag: [0u8; 16],
                },
            }),
        };

        let encoded = encode_frame(&frame).unwrap();
        assert!(encoded.len() > 4); // length prefix + payload
    }
}
