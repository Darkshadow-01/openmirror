use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::crypto::fingerprint::{compute_combined_fingerprint, fingerprint_to_sas_string};
use crate::crypto::kdf::derive_session_keys;
use crate::crypto::kex::compute_shared_secret;
use crate::error::{ProtocolError, TransportError};
use crate::protocol::continuity::{
    AbrFeedback, CapabilityNegotiation, VideoCapabilities, VideoSettings,
};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame_codec::FrameDecoder;
use crate::transport::common::{
    decrypt_audio_frame, decrypt_capabilities_frame, decrypt_device_identity_frame,
    decrypt_video_capabilities_frame, decrypt_video_frame, send_abr_feedback_frame,
    send_control_frame, send_session_info, send_video_settings_frame, PUBKEY_LEN,
};
use crate::transport::key_state::KeyState;
use crate::transport::VideoFrameData;

/// One decoded device→desktop USB frame (ticket #87).
pub enum UsbIncoming {
    Video(VideoFrameData),
    /// Plaintext `AudioFrame::encode()` bytes from the encrypted channel.
    Audio(Vec<u8>),
    /// The device's honest capability advertisement (audio availability).
    Capabilities(CapabilityNegotiation),
    /// The device's probed video codec/quality support (#101).
    VideoCapabilities(VideoCapabilities),
    /// The device's 16-hex discovery fingerprint (#101).
    DeviceIdentity(String),
}

/// Video frame reader — reads encrypted H.264 frames from the Android device.
pub struct VideoReader {
    read_half: OwnedReadHalf,
    frame_decoder: FrameDecoder,
    key_state: Arc<Mutex<KeyState>>,
    replay_guard: crate::protocol::replay_guard::ReplayGuard,
}

impl VideoReader {
    pub async fn read_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        loop {
            if let UsbIncoming::Video(video) = self.read_incoming().await? {
                return Ok(video);
            }
        }
    }

    /// Next decoded device→desktop frame: video, Opus audio, or the capability
    /// report. Video keeps the legacy `read_frame` behavior; the session
    /// runtime uses this to play audio and surface honest capabilities.
    pub async fn read_incoming(&mut self) -> Result<UsbIncoming, TransportError> {
        loop {
            if let Some(frame) = self
                .frame_decoder
                .try_decode()
                .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?
            {
                let (epoch, rx_key) = {
                    let ks = self.key_state.lock().await;
                    (ks.epoch, ks.rx_keys.current.clone())
                };
                return match frame.frame_type {
                    crate::protocol::frame::FrameType::VideoFrame => {
                        decrypt_video_frame(&frame, &rx_key, epoch, &mut self.replay_guard)
                            .map(UsbIncoming::Video)
                    }
                    crate::protocol::frame::FrameType::AudioFrame => {
                        decrypt_audio_frame(&frame, &rx_key, epoch, &mut self.replay_guard)
                            .map(UsbIncoming::Audio)
                    }
                    crate::protocol::frame::FrameType::CapabilityNegotiation => {
                        let plaintext = decrypt_capabilities_frame(
                            &frame,
                            &rx_key,
                            epoch,
                            &mut self.replay_guard,
                        )?;
                        CapabilityNegotiation::decode(&plaintext)
                            .map(UsbIncoming::Capabilities)
                            .map_err(|e| {
                                TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string()))
                            })
                    }
                    crate::protocol::frame::FrameType::VideoCapabilities => {
                        let plaintext = decrypt_video_capabilities_frame(
                            &frame,
                            &rx_key,
                            epoch,
                            &mut self.replay_guard,
                        )?;
                        VideoCapabilities::decode(&plaintext)
                            .map(UsbIncoming::VideoCapabilities)
                            .map_err(|e| {
                                TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string()))
                            })
                    }
                    crate::protocol::frame::FrameType::DeviceIdentity => {
                        decrypt_device_identity_frame(
                            &frame,
                            &rx_key,
                            epoch,
                            &mut self.replay_guard,
                        )
                        .map(UsbIncoming::DeviceIdentity)
                    }
                    other => {
                        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                            format!("unexpected device frame type: {other:?}"),
                        )))
                    }
                };
            }

            let mut chunk = [0u8; 8192];
            // No read timeout here. MediaProjection is silent while the phone
            // screen is static, so a hard timeout kills healthy idle sessions
            // (device-test finding: passive mirroring died every ~10s). Silence
            // surfaces via the UI's 2s stall overlay; session death is EOF
            // (n == 0 below) or an IO error — the only real transport deaths.
            let n = self
                .read_half
                .read(&mut chunk)
                .await
                .map_err(TransportError::Io)?;
            if n == 0 {
                return Err(TransportError::Connection("connection closed".into()));
            }
            self.frame_decoder.feed(&chunk[..n]);
        }
    }
}

/// Control event writer — sends encrypted touch/key/scroll events to the Android device.
pub struct ControlWriter {
    write_half: Arc<Mutex<OwnedWriteHalf>>,
    key_state: Arc<Mutex<KeyState>>,
    seq: AtomicU64,
}

impl ControlWriter {
    pub async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.send_control_inner(event).await?;
        let should_rekey = {
            let ks = self.key_state.lock().await;
            ks.rekeying
        };
        if should_rekey {
            self.do_rekey().await?;
        }
        Ok(())
    }

    async fn send_control_inner(&self, event: &ControlEvent) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut writer = self.write_half.lock().await;
        send_control_frame(&mut *writer, event, &self.key_state, seq).await
    }

    /// G1: announce the desktop display name once, right after the handshake,
    /// from the same control-stream seq space as [`Self::send_control`].
    pub async fn send_session_info(&self) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut writer = self.write_half.lock().await;
        send_session_info(&mut *writer, &self.key_state, seq).await
    }

    /// Ticket #87: one audio-derived ABR sample on the USB control envelope
    /// (frame type 0x0F), same seq/replay space as control frames.
    pub async fn send_abr_feedback(&self, feedback: &AbrFeedback) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut writer = self.write_half.lock().await;
        send_abr_feedback_frame(&mut *writer, feedback, &self.key_state, seq).await
    }

    /// Ticket #101: send live video quality settings on the USB control
    /// envelope (frame type 0x14), same seq/replay space as control frames.
    pub async fn send_video_settings(
        &self,
        settings: &VideoSettings,
    ) -> Result<(), TransportError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let mut writer = self.write_half.lock().await;
        send_video_settings_frame(&mut *writer, settings, &self.key_state, seq).await
    }

    async fn do_rekey(&self) -> Result<(), TransportError> {
        let rekey_event = {
            let mut ks = self.key_state.lock().await;
            ks.prepare_rekey().map_err(TransportError::Crypto)?
        };
        let new_epoch = match &rekey_event {
            ControlEvent::Rekey(r) => r.new_epoch,
            _ => unreachable!(),
        };
        self.send_control_inner(&rekey_event).await?;
        self.key_state
            .lock()
            .await
            .install_rekey(new_epoch)
            .map_err(TransportError::Crypto)?;
        Ok(())
    }
}

pub struct EncryptedStreamTransport {
    pub reader: Mutex<VideoReader>,
    pub writer: Arc<ControlWriter>,
    pub sas: String,
    pub connected: bool,
}

impl EncryptedStreamTransport {
    pub async fn connect(port: u16, _session_id: &str) -> Result<Self, TransportError> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(TransportError::Io)?;

        let local_kp = crate::crypto::keystore::IdentityStore::new()
            .map_err(|_| {
                TransportError::Connection(
                    "OS keychain unavailable; cannot load desktop identity".into(),
                )
            })?
            .load_or_generate()
            .map_err(|_| {
                TransportError::Connection(
                    "failed to load desktop identity from OS keychain".into(),
                )
            })?;
        let local_pub = local_kp.public().as_bytes().to_vec();

        stream
            .write_all(&(PUBKEY_LEN as u32).to_le_bytes())
            .await
            .map_err(TransportError::Io)?;
        stream
            .write_all(&local_pub[..])
            .await
            .map_err(TransportError::Io)?;
        stream.flush().await.map_err(TransportError::Io)?;

        let mut len_buf = [0u8; 4];
        stream
            .read_exact(&mut len_buf)
            .await
            .map_err(TransportError::Io)?;
        let peer_len = u32::from_le_bytes(len_buf) as usize;
        if peer_len != PUBKEY_LEN {
            return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
                format!("unexpected pubkey len: {peer_len}"),
            )));
        }
        let mut peer_pub = [0u8; PUBKEY_LEN];
        stream
            .read_exact(&mut peer_pub)
            .await
            .map_err(TransportError::Io)?;

        let remote_pubkey = crate::crypto::keypair::PublicKey::from_slice(&peer_pub)
            .map_err(TransportError::Crypto)?;
        let shared = compute_shared_secret(local_kp.private(), &remote_pubkey)
            .map_err(TransportError::Crypto)?;
        let (d2s, s2d) = derive_session_keys(&shared).map_err(TransportError::Crypto)?;

        let local_pubkey = local_kp.public();
        let combined_fp = compute_combined_fingerprint(&local_pubkey, &remote_pubkey);
        let sas = fingerprint_to_sas_string(&combined_fp);
        tracing::info!(sas, "[encrypted] handshake complete");

        let (read_half, write_half) = stream.into_split();

        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(shared, d2s, s2d).map_err(TransportError::Crypto)?,
        ));

        let reader = VideoReader {
            read_half,
            frame_decoder: FrameDecoder::new(),
            key_state: key_state.clone(),
            replay_guard: crate::protocol::replay_guard::ReplayGuard::new(),
        };

        let writer = Arc::new(ControlWriter {
            write_half: Arc::new(Mutex::new(write_half)),
            key_state,
            seq: AtomicU64::new(1),
        });

        // G1: tell the device which desktop is mirroring it ("in use by …").
        // Devices that predate the type ignore unknown frame types.
        writer.send_session_info().await?;

        Ok(Self {
            reader: Mutex::new(reader),
            writer,
            sas,
            connected: true,
        })
    }

    pub fn sas(&self) -> &str {
        &self.sas
    }
}

#[async_trait::async_trait]
impl crate::transport::Transport for EncryptedStreamTransport {
    async fn read_video_frame(&mut self) -> Result<VideoFrameData, TransportError> {
        let mut reader = self.reader.lock().await;
        reader.read_frame().await
    }

    async fn send_control(&self, event: &ControlEvent) -> Result<(), TransportError> {
        self.writer.send_control(event).await
    }

    async fn handshake(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    async fn heartbeat(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn disconnect(&mut self) {
        self.connected = false;
    }
}

pub async fn connect_and_split(
    port: u16,
    session_id: &str,
) -> Result<(VideoReader, Arc<ControlWriter>, String), TransportError> {
    let t = EncryptedStreamTransport::connect(port, session_id).await?;
    let r = t.reader.into_inner();
    Ok((r, t.writer, t.sas))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::aead::{self, Nonce};
    use crate::crypto::kdf::EncryptionKey;
    use crate::crypto::kex::SharedSecret;
    use crate::protocol::control::{KeyAction, KeyEvent, TextEvent};
    use crate::protocol::frame::{Frame, FramePayload, FrameType, VideoFrame};
    use crate::transport::common::{CONTROL_AAD, CONTROL_STREAM_ID, VIDEO_AAD, VIDEO_STREAM_ID};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Device-test regression: MediaProjection is silent while the phone
    /// screen is static, so a hard read timeout killed healthy idle sessions
    /// (passive mirroring died every ~10s, device test 2026-10-11). With a
    /// paused clock the runtime jumps past the old 10s deadline while the
    /// socket is quiet — pre-fix code errored exactly there; the fixed loop
    /// must keep waiting and return the frame that eventually arrives.
    #[tokio::test(start_paused = true)]
    async fn stalled_read_is_not_fatal_and_frame_resumes_when_it_arrives() {
        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(
                SharedSecret([7u8; 32]),
                EncryptionKey::from_bytes([8u8; 32]),
                EncryptionKey::from_bytes([9u8; 32]),
            )
            .unwrap(),
        ));

        // One video frame, encrypted the way the device encrypts it.
        let seq = 1u64;
        let nonce = Nonce::from_seq_and_stream(seq, VIDEO_STREAM_ID);
        let ciphertext = aead::encrypt(
            &EncryptionKey::from_bytes([9u8; 32]),
            &nonce,
            VIDEO_AAD,
            b"fake-h264",
        )
        .unwrap();
        let frame = Frame {
            frame_type: FrameType::VideoFrame,
            seq,
            timestamp_us: 42,
            stream_id: VIDEO_STREAM_ID,
            payload: FramePayload::Video(VideoFrame {
                seq,
                timestamp_us: 42,
                codec: 0,
                is_keyframe: true,
                width: 1080,
                height: 2400,
                data: ciphertext,
            }),
        };
        let payload = bincode::serialize(&frame).unwrap();
        let mut wire = Vec::with_capacity(4 + payload.len());
        wire.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        wire.extend_from_slice(&payload);

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            // Silence longer than the old 10s timeout: under the old code the
            // reader's timer fired first and the test failed with
            // "video read timeout (10s)".
            tokio::time::sleep(std::time::Duration::from_secs(11)).await;
            sock.write_all(&wire).await.unwrap();
        });

        let (read_half, _write_half) = tokio::net::TcpStream::connect(addr)
            .await
            .unwrap()
            .into_split();
        let mut reader = VideoReader {
            read_half,
            frame_decoder: FrameDecoder::new(),
            key_state,
            replay_guard: crate::protocol::replay_guard::ReplayGuard::new(),
        };

        let (got_seq, ts, w, h, is_key, plaintext) = reader.read_frame().await.unwrap();
        assert_eq!(got_seq, seq);
        assert_eq!(ts, 42);
        assert_eq!((w, h), (1080, 2400));
        assert!(is_key);
        assert_eq!(plaintext, b"fake-h264");
        server.await.unwrap();
    }

    /// Upfront capability/video-capability/identity/audio frames before video.
    /// One reader must decode every frame in order, and the audio plaintext must decode through the shared Opus
    /// pipeline (capture → decode parity with LAN).
    #[tokio::test]
    async fn usb_audio_and_capabilities_frames_decode_before_video() {
        use crate::audio::decoder::{AudioDecoder, OPUS_MONO_20MS_FIXTURE};
        use crate::protocol::continuity::{
            AudioFrame, CapabilityNegotiation, VideoCapabilities, VideoCodecSupport,
            AUDIO_OPUS_SAMPLE_RATE_HZ, CAPABILITY_AUDIO, PROTOCOL_VERSION, STREAM_ID_AUDIO,
            STREAM_ID_HANDSHAKE, VIDEO_CODEC_H264,
        };
        use crate::transport::common::{AUDIO_AAD, CAPABILITIES_AAD};

        let s2d = EncryptionKey::from_bytes([9u8; 32]);
        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(
                SharedSecret([7u8; 32]),
                EncryptionKey::from_bytes([8u8; 32]),
                s2d.clone(),
            )
            .unwrap(),
        ));

        fn wire(frame: &Frame) -> Vec<u8> {
            let payload = bincode::serialize(frame).unwrap();
            let mut buf = Vec::with_capacity(4 + payload.len());
            buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            buf.extend_from_slice(&payload);
            buf
        }

        let caps = CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: CAPABILITY_AUDIO,
            display_name: "Android".into(),
        };
        let caps_wire = wire(&Frame {
            frame_type: FrameType::CapabilityNegotiation,
            seq: 0,
            timestamp_us: 0,
            stream_id: STREAM_ID_HANDSHAKE,
            payload: FramePayload::Capabilities(
                aead::encrypt(
                    &s2d,
                    &Nonce::from_seq_and_stream(0, STREAM_ID_HANDSHAKE),
                    CAPABILITIES_AAD,
                    &caps.encode().unwrap(),
                )
                .unwrap(),
            ),
        });

        let video_caps = VideoCapabilities {
            codecs: vec![VideoCodecSupport {
                codec: VIDEO_CODEC_H264,
                max_width: 1920,
                max_height: 1080,
                max_fps: 60,
                min_bitrate_kbps: 1_000,
                max_bitrate_kbps: 12_000,
            }],
        };
        let video_caps_wire = wire(&Frame {
            frame_type: FrameType::VideoCapabilities,
            seq: 1,
            timestamp_us: 0,
            stream_id: STREAM_ID_HANDSHAKE,
            payload: FramePayload::VideoCapabilities(
                aead::encrypt(
                    &s2d,
                    &Nonce::from_seq_and_stream(1, STREAM_ID_HANDSHAKE),
                    CAPABILITIES_AAD,
                    &video_caps.encode().unwrap(),
                )
                .unwrap(),
            ),
        });
        let identity_wire = wire(&Frame {
            frame_type: FrameType::DeviceIdentity,
            seq: 2,
            timestamp_us: 0,
            stream_id: STREAM_ID_HANDSHAKE,
            payload: FramePayload::DeviceIdentity(
                aead::encrypt(
                    &s2d,
                    &Nonce::from_seq_and_stream(2, STREAM_ID_HANDSHAKE),
                    CAPABILITIES_AAD,
                    b"0011223344556677",
                )
                .unwrap(),
            ),
        });

        let audio = AudioFrame {
            seq: 3,
            timestamp_us: 60_000,
            sample_rate_hz: AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels: 1,
            opus: OPUS_MONO_20MS_FIXTURE.to_vec(),
        };
        let audio_wire = wire(&Frame {
            frame_type: FrameType::AudioFrame,
            seq: 3,
            timestamp_us: 60_000,
            stream_id: STREAM_ID_AUDIO,
            payload: FramePayload::Audio(
                aead::encrypt(
                    &s2d,
                    &Nonce::from_seq_and_stream(3, STREAM_ID_AUDIO),
                    AUDIO_AAD,
                    &audio.encode().unwrap(),
                )
                .unwrap(),
            ),
        });

        let video_wire = wire(&Frame {
            frame_type: FrameType::VideoFrame,
            seq: 1,
            timestamp_us: 42,
            stream_id: VIDEO_STREAM_ID,
            payload: FramePayload::Video(VideoFrame {
                seq: 1,
                timestamp_us: 42,
                codec: 0,
                is_keyframe: true,
                width: 1080,
                height: 2400,
                data: aead::encrypt(
                    &s2d,
                    &Nonce::from_seq_and_stream(1, VIDEO_STREAM_ID),
                    VIDEO_AAD,
                    b"fake-h264",
                )
                .unwrap(),
            }),
        });

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            sock.write_all(&caps_wire).await.unwrap();
            sock.write_all(&video_caps_wire).await.unwrap();
            sock.write_all(&identity_wire).await.unwrap();
            sock.write_all(&audio_wire).await.unwrap();
            sock.write_all(&video_wire).await.unwrap();
        });

        let (read_half, _write_half) = tokio::net::TcpStream::connect(addr)
            .await
            .unwrap()
            .into_split();
        let mut reader = VideoReader {
            read_half,
            frame_decoder: FrameDecoder::new(),
            key_state,
            replay_guard: crate::protocol::replay_guard::ReplayGuard::new(),
        };

        match reader.read_incoming().await.unwrap() {
            UsbIncoming::Capabilities(got) => {
                assert_eq!(got, caps);
                assert_ne!(got.capabilities & CAPABILITY_AUDIO, 0);
            }
            _ => panic!("expected capability report first"),
        }
        match reader.read_incoming().await.unwrap() {
            UsbIncoming::VideoCapabilities(got) => assert_eq!(got, video_caps),
            _ => panic!("expected video capabilities second"),
        }
        match reader.read_incoming().await.unwrap() {
            UsbIncoming::DeviceIdentity(got) => assert_eq!(got, "0011223344556677"),
            _ => panic!("expected device identity third"),
        }
        let plaintext = match reader.read_incoming().await.unwrap() {
            UsbIncoming::Audio(plaintext) => plaintext,
            _ => panic!("expected audio fourth"),
        };
        let decoded = AudioFrame::decode(&plaintext).expect("decode audio frame");
        assert_eq!(decoded, audio);
        let pcm = AudioDecoder::new(1)
            .unwrap()
            .decode(&decoded)
            .expect("opus decode");
        assert!(pcm.samples.iter().any(|s| s.abs() > 0.001));

        match reader.read_incoming().await.unwrap() {
            UsbIncoming::Video((seq, ts, w, h, is_key, data)) => {
                assert_eq!((seq, ts, w, h, is_key), (1, 42, 1080, 2400, true));
                assert_eq!(data, b"fake-h264");
            }
            _ => panic!("expected video last"),
        }
        server.await.unwrap();
    }

    /// Ticket #87: desktop→device ABR feedback over USB uses the control
    /// envelope (0x0F), control AAD/key and stream-2 replay space.
    #[tokio::test]
    async fn usb_abr_feedback_is_sealed_on_control_envelope() {
        use crate::protocol::continuity::{AbrFeedback, FRAME_TYPE_ABR_FEEDBACK};
        use crate::transport::common::CONTROL_AAD;
        use tokio::io::AsyncReadExt;

        let d2s = EncryptionKey::from_bytes([3u8; 32]);
        let s2d = EncryptionKey::from_bytes([4u8; 32]);
        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(SharedSecret([7u8; 32]), d2s.clone(), s2d).unwrap(),
        ));

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut len_buf = [0u8; 4];
            sock.read_exact(&mut len_buf).await.unwrap();
            let len = u32::from_le_bytes(len_buf) as usize;
            let mut frame = vec![0u8; len];
            sock.read_exact(&mut frame).await.unwrap();
            frame
        });

        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (_read, write) = stream.into_split();
        let writer = ControlWriter {
            write_half: Arc::new(Mutex::new(write)),
            key_state,
            seq: AtomicU64::new(1),
        };
        let expected = AbrFeedback {
            seq: 0,
            rtt_us: 0,
            decode_p50_us: 1_000,
            target_bitrate_kbps: 6_000,
        };
        writer.send_abr_feedback(&expected).await.unwrap();
        let frame = server.await.unwrap();

        assert_eq!(
            u32::from_le_bytes(frame[0..4].try_into().unwrap()),
            FRAME_TYPE_ABR_FEEDBACK
        );
        assert_eq!(u32::from_le_bytes(frame[4..8].try_into().unwrap()), 0);
        let seq = u64::from_le_bytes(frame[8..16].try_into().unwrap());
        assert_eq!(seq, 1);
        assert_eq!(u32::from_le_bytes(frame[16..20].try_into().unwrap()), 2);
        let ct_len = u32::from_le_bytes(frame[20..24].try_into().unwrap()) as usize;
        assert_eq!(frame.len(), 24 + ct_len + 16);
        let ct = aead::Ciphertext {
            data: frame[24..24 + ct_len].to_vec(),
            tag: frame[24 + ct_len..].try_into().unwrap(),
        };
        let nonce = Nonce::from_seq_and_stream(seq, 2);
        let plaintext = aead::decrypt(&d2s, &nonce, CONTROL_AAD, &ct).unwrap();
        assert_eq!(AbrFeedback::decode(&plaintext).unwrap(), expected);
    }

    async fn read_usb_control_frame(
        stream: &mut TcpStream,
        rx_key: &EncryptionKey,
    ) -> ControlEvent {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf).await.unwrap();
        let len = u32::from_le_bytes(len_buf) as usize;
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).await.unwrap();
        assert_eq!(
            u32::from_le_bytes(body[0..4].try_into().unwrap()),
            0x03,
            "control frame type"
        );
        assert_eq!(
            u32::from_le_bytes(body[4..8].try_into().unwrap()),
            0,
            "epoch"
        );
        let seq = u64::from_le_bytes(body[8..16].try_into().unwrap());
        assert_eq!(
            u32::from_le_bytes(body[16..20].try_into().unwrap()),
            CONTROL_STREAM_ID
        );
        let data_len = u32::from_le_bytes(body[20..24].try_into().unwrap()) as usize;
        assert_eq!(body.len(), 24 + data_len + 16);
        let ciphertext = aead::Ciphertext {
            data: body[24..24 + data_len].to_vec(),
            tag: body[24 + data_len..].try_into().unwrap(),
        };
        let nonce = Nonce::from_seq_and_stream(seq, CONTROL_STREAM_ID);
        let plaintext = aead::decrypt(rx_key, &nonce, CONTROL_AAD, &ciphertext).unwrap();
        bincode::deserialize(&plaintext).unwrap()
    }

    #[tokio::test]
    async fn control_writer_carries_key_metadata_and_text_over_encrypted_usb_stream() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let accept = tokio::spawn(async move { listener.accept().await.unwrap().0 });
        let client = TcpStream::connect(addr).await.unwrap();
        let mut server = accept.await.unwrap();
        let (_client_read, client_write) = client.into_split();

        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(
                SharedSecret([7u8; 32]),
                EncryptionKey::from_bytes([8u8; 32]),
                EncryptionKey::from_bytes([9u8; 32]),
            )
            .unwrap(),
        ));
        let rx_key = EncryptionKey::from_bytes([8u8; 32]);
        let writer = ControlWriter {
            write_half: Arc::new(Mutex::new(client_write)),
            key_state,
            seq: AtomicU64::new(1),
        };

        let key_event = KeyEvent {
            keycode: 29,
            action: KeyAction::Down,
            character: Some('é'),
            modifiers: 0x1001,
            timestamp_us: 77,
        };
        writer
            .send_control(&ControlEvent::Key(key_event.clone()))
            .await
            .unwrap();
        assert_eq!(
            read_usb_control_frame(&mut server, &rx_key).await,
            ControlEvent::Key(key_event.clone())
        );

        let repeat_event = ControlEvent::Key(KeyEvent {
            action: KeyAction::Down,
            timestamp_us: 78,
            ..key_event
        });
        writer.send_control(&repeat_event).await.unwrap();
        assert_eq!(
            read_usb_control_frame(&mut server, &rx_key).await,
            repeat_event
        );

        let text_event = ControlEvent::Text(TextEvent {
            text: "héllo 🚀".into(),
        });
        writer.send_control(&text_event).await.unwrap();
        assert_eq!(
            read_usb_control_frame(&mut server, &rx_key).await,
            text_event
        );
    }

    /// USB Rotate path: `ControlWriter` (used by `ControlSender::Usb`) writes
    /// an encrypted Rotate control event that the device-side key/parser
    /// decrypts as `ControlEvent::Rotate` with the exact quarter-turn.
    #[tokio::test]
    async fn control_writer_sends_encrypted_rotate_event() {
        use crate::crypto::aead::Ciphertext;
        use crate::protocol::control::RotateEvent;
        use crate::transport::common::{CONTROL_AAD, CONTROL_STREAM_ID};
        use tokio::io::AsyncReadExt;

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let (client, accepted) =
            tokio::join!(tokio::net::TcpStream::connect(addr), listener.accept());
        let (_client_read, client_write) = client.unwrap().into_split();
        let (mut device_read, _device_write) = accepted.unwrap().0.into_split();

        let shared = crate::crypto::kex::SharedSecret([7u8; 32]);
        let d2s = EncryptionKey::from_bytes([9u8; 32]);
        let s2d = EncryptionKey::from_bytes([8u8; 32]);
        let key_state = Arc::new(Mutex::new(
            KeyState::from_derived(shared, d2s.clone(), s2d).unwrap(),
        ));
        let writer = ControlWriter {
            write_half: Arc::new(Mutex::new(client_write)),
            key_state,
            seq: AtomicU64::new(1),
        };

        let expected = ControlEvent::Rotate(RotateEvent {
            rotation: 2,
            timestamp_us: 123_456,
        });
        writer.send_control(&expected).await.unwrap();

        let mut len_buf = [0u8; 4];
        device_read.read_exact(&mut len_buf).await.unwrap();
        let mut body = vec![0u8; u32::from_le_bytes(len_buf) as usize];
        device_read.read_exact(&mut body).await.unwrap();

        assert_eq!(u32::from_le_bytes(body[0..4].try_into().unwrap()), 0x03);
        assert_eq!(u32::from_le_bytes(body[4..8].try_into().unwrap()), 0);
        assert_eq!(u64::from_le_bytes(body[8..16].try_into().unwrap()), 1);
        assert_eq!(
            u32::from_le_bytes(body[16..20].try_into().unwrap()),
            CONTROL_STREAM_ID
        );
        let cipher_len = u32::from_le_bytes(body[20..24].try_into().unwrap()) as usize;
        let data = body[24..24 + cipher_len].to_vec();
        let tag: [u8; 16] = body[24 + cipher_len..].try_into().unwrap();
        let nonce = Nonce::from_seq_and_stream(1, CONTROL_STREAM_ID);
        let plaintext =
            aead::decrypt(&d2s, &nonce, CONTROL_AAD, &Ciphertext { data, tag }).unwrap();
        let decoded: ControlEvent = bincode::deserialize(&plaintext).unwrap();
        assert!(matches!(
            decoded,
            ControlEvent::Rotate(RotateEvent {
                rotation: 2,
                timestamp_us: 123_456
            })
        ));
    }
}
