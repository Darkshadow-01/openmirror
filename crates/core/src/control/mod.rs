use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::protocol::control::ControlEvent;
use crate::protocol::frame::Frame;
use crate::protocol::frame::FramePayload;
use crate::protocol::frame::FrameType;
use crate::protocol::frame_codec::{encode_frame, FrameDecoder};
use crate::protocol::handshake::HandshakePayload;
use crate::session::codec::EncryptedCodec;
use crate::session::handshake::{HandshakeState, SasFingerprint};

pub struct SessionController {
    reader: Arc<Mutex<OwnedReadHalf>>,
    writer: Arc<Mutex<OwnedWriteHalf>>,
    codec: Arc<Mutex<Option<EncryptedCodec>>>,
    fingerprint: Arc<Mutex<Option<SasFingerprint>>>,
}

impl SessionController {
    pub async fn connect(port: u16, session_id: &str) -> Result<Arc<Self>, String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| format!("connect: {e}"))?;

        let mut handshake = HandshakeState::new();

        let hello = handshake.build_hello(session_id, 3, "openmirror-desktop");
        let hello_frame = Frame {
            frame_type: FrameType::Handshake,
            seq: 0,
            timestamp_us: 0,
            stream_id: 0,
            payload: FramePayload::Handshake(hello),
        };
        let hello_bytes = encode_frame(&hello_frame).map_err(|e| format!("encode hello: {e}"))?;

        stream
            .write_all(&hello_bytes)
            .await
            .map_err(|e| format!("send hello: {e}"))?;
        stream.flush().await.map_err(|e| format!("flush: {e}"))?;

        let mut decoder = FrameDecoder::new();
        let peer_hello: HandshakePayload = loop {
            let mut chunk = [0u8; 8192];
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("read hello: {e}"))?;
            if n == 0 {
                return Err("connection closed during handshake".into());
            }
            decoder.feed(&chunk[..n]);
            if let Some(frame) = decoder.try_decode().map_err(|e| format!("decode: {e}"))? {
                match frame.payload {
                    FramePayload::Handshake(p) => break p,
                    _ => return Err("expected handshake frame".into()),
                }
            }
        };

        let (d2s, s2d, sas) = handshake
            .process_hello(&peer_hello)
            .map_err(|e| format!("handshake: {e}"))?;

        let codec = EncryptedCodec::new(d2s, s2d);
        let (reader, writer) = stream.into_split();

        let controller = Arc::new(Self {
            reader: Arc::new(Mutex::new(reader)),
            writer: Arc::new(Mutex::new(writer)),
            codec: Arc::new(Mutex::new(Some(codec))),
            fingerprint: Arc::new(Mutex::new(Some(sas))),
        });

        Ok(controller)
    }

    pub async fn send_control(self: &Arc<Self>, event: ControlEvent) -> Result<(), String> {
        let codec = self.codec.lock().await;
        let Some(ref codec) = *codec else {
            return Err("encryption not established".into());
        };

        let payload = FramePayload::Control(event);
        let wire = codec
            .encrypt_control(&payload)
            .map_err(|e| format!("encrypt: {e}"))?;

        let mut writer = self.writer.lock().await;
        writer
            .write_all(&wire)
            .await
            .map_err(|e| format!("write: {e}"))?;
        writer.flush().await.map_err(|e| format!("flush: {e}"))
    }

    pub async fn fingerprint(&self) -> Option<SasFingerprint> {
        self.fingerprint.lock().await.clone()
    }

    pub fn reader(&self) -> Arc<Mutex<OwnedReadHalf>> {
        self.reader.clone()
    }

    pub fn codec(&self) -> Arc<Mutex<Option<EncryptedCodec>>> {
        self.codec.clone()
    }
}
