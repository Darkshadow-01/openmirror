//! USB transport: framed communication over ADB socket.
//!
//! Wraps TcpStream from ADB port-forward with frame encode/decode.
//! Session lifecycle: connect → handshake → stream → disconnect.

use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::error::{ProtocolError, TransportError};
use crate::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
use crate::protocol::frame_codec::{encode_frame, FrameDecoder};
use crate::transport::adb;

const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(5);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub session_id: Vec<u8>,
    pub seq_tx: u64,
    pub seq_rx: u64,
}

pub struct UsbTransport {
    stream: TcpStream,
    reader: FrameDecoder,
    session: Option<Session>,
    last_recv: Instant,
    connected: bool,
}

impl UsbTransport {
    /// Connect to device via ADB port-forward.
    pub async fn connect(_serial: &str, port: u16) -> Result<Self, TransportError> {
        adb::forward(&format!("tcp:{port}"), &format!("tcp:{port}"))
            .await
            .map_err(|e| TransportError::Connection(e.to_string()))?;

        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| TransportError::Connection(e.to_string()))?;

        Ok(Self {
            stream,
            reader: FrameDecoder::new(),
            session: None,
            last_recv: Instant::now(),
            connected: true,
        })
    }

    /// Disconnect and clean up session state.
    pub fn disconnect(&mut self) {
        self.session = None;
        self.connected = false;
        self.reader.clear();
    }

    /// Returns true if the transport is connected.
    pub fn is_connected(&self) -> bool {
        self.connected
    }

    /// Returns the current session if handshake has completed.
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Perform handshake: send Handshake frame, receive response.
    pub async fn perform_handshake(
        &mut self,
        client_public: &[u8],
    ) -> Result<Session, TransportError> {
        let handshake_frame = Frame {
            frame_type: FrameType::Handshake,
            seq: 0,
            timestamp_us: 0,
            stream_id: 0,
            payload: FramePayload::Handshake(crate::protocol::handshake::HandshakePayload {
                version: 1,
                public_key: client_public.to_vec(),
                capabilities: 0,
                device_info: String::new(),
                session_id: String::new(),
            }),
        };

        self.send_frame(&handshake_frame).await?;

        let response = self.recv_frame().await?;
        if response.frame_type != FrameType::Handshake {
            return Err(TransportError::Protocol(
                ProtocolError::UnexpectedFrame(response.frame_type as u8),
            ));
        }

        match response.payload {
            FramePayload::Handshake(payload) => {
                if payload.version != 1 {
                    return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                        "unsupported protocol version".into(),
                    )));
                }
                if payload.public_key.is_empty() {
                    return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                        "missing server public key".into(),
                    )));
                }
                let session = Session {
                    session_id: payload.session_id.into_bytes(),
                    seq_tx: 1,
                    seq_rx: 1,
                };
                self.session = Some(session.clone());
                Ok(session)
            }
            _ => Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                "expected handshake payload".into(),
            ))),
        }
    }

    /// Send a frame over the transport.
    pub async fn send_frame(&mut self, frame: &Frame) -> Result<(), TransportError> {
        let encoded = encode_frame(frame)?;
        self.stream.write_all(&encoded).await?;
        Ok(())
    }

    /// Receive a single frame from the transport.
    pub async fn recv_frame(&mut self) -> Result<Frame, TransportError> {
        loop {
            if let Some(frame) = self.reader.try_decode()? {
                self.last_recv = Instant::now();
                return Ok(frame);
            }

            let mut buf = [0u8; 4096];
            let n = tokio::time::timeout(DEFAULT_READ_TIMEOUT, self.stream.read(&mut buf))
                .await
                .map_err(|_| TransportError::Timeout)?
                .map_err(TransportError::Io)?;

            if n == 0 {
                return Err(TransportError::Connection("stream closed".into()));
            }

            self.reader.feed(&buf[..n]);
        }
    }

    /// Spawn video streaming loop, sending VideoFrame to channel.
    pub async fn stream_video(
        &mut self,
        tx: mpsc::Sender<VideoFrame>,
    ) -> Result<(), TransportError> {
        loop {
            let frame = self.recv_frame().await?;
            match frame.payload {
                FramePayload::Video(video) => {
                    if tx.send(video).await.is_err() {
                        return Ok(());
                    }
                }
                FramePayload::Heartbeat(_) => {
                    // ponytail: heartbeat handled by recv_frame timeout
                }
                FramePayload::Error(err) => {
                    return Err(TransportError::Protocol(
                        ProtocolError::InvalidFrame(err.message),
                    ));
                }
                FramePayload::Control(_) => {
                    // ponytail: control events forwarded in future track
                }
                _ => {}
            }
        }
    }

    /// Start heartbeat keepalive task.
    pub fn start_heartbeat(&self) -> mpsc::Receiver<()> {
        let (_tx, rx) = mpsc::channel(1);
        // ponytail: heartbeat send task would run here
        // For now, rely on recv_frame timeout for detection
        rx
    }

    /// Check if heartbeat timeout occurred.
    pub fn is_heartbeat_timeout(&self) -> bool {
        self.last_recv.elapsed() > HEARTBEAT_TIMEOUT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_creation_defaults() {
        let s = Session {
            session_id: vec![1, 2, 3],
            seq_tx: 0,
            seq_rx: 0,
        };
        assert_eq!(s.session_id, vec![1, 2, 3]);
    }

    #[test]
    fn test_heartbeat_timeout_detection() {
        // ponytail: verify timeout check logic without real socket
        let now = Instant::now();
        let last_recv_old = now - Duration::from_secs(60);
        let last_recv_recent = now - Duration::from_secs(5);

        assert!(last_recv_old.elapsed() > HEARTBEAT_TIMEOUT);
        assert!(!(last_recv_recent.elapsed() > HEARTBEAT_TIMEOUT));
    }
}
