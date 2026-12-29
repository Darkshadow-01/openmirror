// Shared transport logic used by both USB (encrypted_stream) and WiFi (QUIC).
//
// Eliminates ~100 lines of duplication between the two transports.

use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use crate::crypto::kdf::EncryptionKey;
use crate::error::{CryptoError, ProtocolError, TransportError};
use crate::protocol::continuity::{
    AbrFeedback, VideoSettings, FRAME_TYPE_ABR_FEEDBACK, FRAME_TYPE_VIDEO_SETTINGS,
    STREAM_ID_AUDIO, STREAM_ID_HANDSHAKE,
};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame::{Frame, FramePayload, FrameType, SESSION_INFO_MAX_BYTES};
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::key_state::KeyState;
use crate::transport::VideoFrameData;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

pub const CONTROL_STREAM_ID: u32 = 2;
pub const VIDEO_STREAM_ID: u32 = 1;
pub const PUBKEY_LEN: usize = 32;
pub const CONTROL_AAD: &[u8] = b"openmirror-control";
pub(crate) const VIDEO_AAD: &[u8] = b"openmirror-video";
/// USB device→desktop Opus audio AAD (ticket #87).
pub const AUDIO_AAD: &[u8] = b"openmirror-audio";
/// USB device→desktop capability-report AAD (ticket #87).
pub const CAPABILITIES_AAD: &[u8] = b"openmirror-caps";

/// G1: envelope frame type carrying the desktop display name (plaintext is the
/// name itself, encrypted under the control key). Re-exported from the
/// protocol module; devices that predate it ignore unknown frame types.
pub use crate::protocol::frame::SESSION_INFO_FRAME_TYPE;

/// Encrypt a control event and write the binary frame to the writer.
pub async fn send_control_frame(
    writer: &mut (impl AsyncWriteExt + Unpin),
    event: &ControlEvent,
    key_state: &Mutex<KeyState>,
    seq: u64,
) -> Result<(), TransportError> {
    let plaintext = bincode::serialize(event)
        .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;

    let (nonce, tx_key, epoch) = {
        let mut ks = key_state.lock().await;
        let epoch = ks.epoch;
        let nonce = ks.tx_nonce(seq, CONTROL_STREAM_ID);
        let key = ks.tx_keys.current.clone();
        // F4③: the discarded bool meant `rekeying` never flipped and epoch
        // rotation was unreachable dead code. Propagate the threshold —
        // `Transport::send_control` polls `rekeying` after each frame and
        // runs `do_rekey` (prepare → send Rekey → install).
        if ks.record_tx_frame() {
            ks.rekeying = true;
        }
        (nonce, key, epoch)
    };

    let ciphertext =
        encrypt(&tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;

    let buf = build_control_frame(&ciphertext, seq, epoch);
    writer.write_all(&buf).await.map_err(TransportError::Io)?;
    writer.flush().await.map_err(TransportError::Io)?;
    Ok(())
}

/// Encrypt and write the local display name as frame_type SESSION_INFO (G1).
///
/// Uses the control stream's key, nonce space, and AAD, so devices parse it
/// with the exact same envelope code as control frames; sent once right after
/// the handshake so the device can show "in use by <name>".
pub async fn send_session_info(
    writer: &mut (impl AsyncWriteExt + Unpin),
    key_state: &Mutex<KeyState>,
    seq: u64,
) -> Result<(), TransportError> {
    let plaintext = local_display_name().into_bytes();

    let (nonce, tx_key, epoch) = {
        let mut ks = key_state.lock().await;
        let epoch = ks.epoch;
        let nonce = ks.tx_nonce(seq, CONTROL_STREAM_ID);
        let key = ks.tx_keys.current.clone();
        // Same threshold propagation as `send_control_frame` (F4③) —
        // session-info counts as a TX frame; it is one-shot at handshake so
        // firing is unreachable in practice, but the bool must never be
        // dropped again.
        if ks.record_tx_frame() {
            ks.rekeying = true;
        }
        (nonce, key, epoch)
    };

    let ciphertext =
        encrypt(&tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;

    let buf = build_session_info_frame(&ciphertext, seq, epoch);
    writer.write_all(&buf).await.map_err(TransportError::Io)?;
    writer.flush().await.map_err(TransportError::Io)?;
    Ok(())
}

/// Local display name announced to the device (G1): the machine hostname,
/// sanitized to printable characters and truncated to
/// [`SESSION_INFO_MAX_BYTES`] at a char boundary, with a fixed fallback.
fn local_display_name() -> String {
    let host = hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .unwrap_or_default();
    display_name_from(&host)
}

/// Pure part of [`local_display_name`] (unit-tested): trim, sanitize, fall
/// back when nothing displayable remains.
fn display_name_from(host: &str) -> String {
    let cleaned = sanitize_display_name(host.trim());
    if cleaned.is_empty() {
        "OpenMirror Desktop".to_string()
    } else {
        cleaned
    }
}

/// Drop control characters, then truncate to 64 bytes on a char boundary.
fn sanitize_display_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    if cleaned.len() <= SESSION_INFO_MAX_BYTES {
        return cleaned;
    }
    let mut end = SESSION_INFO_MAX_BYTES;
    while !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_string()
}

/// Build the binary wire frame for an encrypted control event.
///
/// Public for cross-language vector generation (`tests/gen_vectors.rs`): both
/// Android APKs assert their control-frame parser against the exact bytes
/// produced here (G0 wire repair).
pub fn build_control_frame(ciphertext: &Ciphertext, seq: u64, epoch: u32) -> Vec<u8> {
    build_encrypted_frame(0x03, ciphertext, seq, epoch, CONTROL_STREAM_ID)
}

/// Build the binary wire frame for a session-info (display name) envelope.
///
/// Same layout and key material as a control frame, only the frame type
/// differs — the device's control decrypt path parses it unchanged (G1).
pub fn build_session_info_frame(ciphertext: &Ciphertext, seq: u64, epoch: u32) -> Vec<u8> {
    build_encrypted_frame(
        SESSION_INFO_FRAME_TYPE,
        ciphertext,
        seq,
        epoch,
        CONTROL_STREAM_ID,
    )
}

/// Build the binary wire frame for one desktop→device ABR feedback sample
/// (ticket #87 USB audio parity). Same control-key envelope and replay space
/// as control/session-info; the device validates and tracks the target.
pub fn build_abr_feedback_frame(ciphertext: &Ciphertext, seq: u64, epoch: u32) -> Vec<u8> {
    build_encrypted_frame(
        FRAME_TYPE_ABR_FEEDBACK,
        ciphertext,
        seq,
        epoch,
        CONTROL_STREAM_ID,
    )
}

/// Build the binary wire frame for desktop→device video quality settings
/// (#101): raw control-envelope frame type 0x14 on the frozen control stream.
pub fn build_video_settings_frame(ciphertext: &Ciphertext, seq: u64, epoch: u32) -> Vec<u8> {
    build_encrypted_frame(
        FRAME_TYPE_VIDEO_SETTINGS,
        ciphertext,
        seq,
        epoch,
        CONTROL_STREAM_ID,
    )
}

/// Encrypt and write one video settings frame on the USB control envelope.
pub async fn send_video_settings_frame(
    writer: &mut (impl AsyncWriteExt + Unpin),
    settings: &VideoSettings,
    key_state: &Mutex<KeyState>,
    seq: u64,
) -> Result<(), TransportError> {
    settings.validate().map_err(TransportError::Protocol)?;
    let plaintext = settings
        .encode()
        .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;
    let (nonce, tx_key, epoch) = {
        let ks = key_state.lock().await;
        (
            ks.tx_nonce(seq, CONTROL_STREAM_ID),
            ks.tx_keys.current.clone(),
            ks.epoch,
        )
    };
    let ciphertext =
        encrypt(&tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;
    let buf = build_video_settings_frame(&ciphertext, seq, epoch);
    writer.write_all(&buf).await.map_err(TransportError::Io)?;
    writer.flush().await.map_err(TransportError::Io)?;
    Ok(())
}

/// Encrypt and write one ABR feedback sample on the USB control envelope.
pub async fn send_abr_feedback_frame(
    writer: &mut (impl AsyncWriteExt + Unpin),
    feedback: &AbrFeedback,
    key_state: &Mutex<KeyState>,
    seq: u64,
) -> Result<(), TransportError> {
    let plaintext = feedback
        .encode()
        .map_err(|e| TransportError::Protocol(ProtocolError::InvalidFrame(e.to_string())))?;
    let (nonce, tx_key, epoch) = {
        let ks = key_state.lock().await;
        (
            ks.tx_nonce(seq, CONTROL_STREAM_ID),
            ks.tx_keys.current.clone(),
            ks.epoch,
        )
    };
    let ciphertext =
        encrypt(&tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;
    let buf = build_abr_feedback_frame(&ciphertext, seq, epoch);
    writer.write_all(&buf).await.map_err(TransportError::Io)?;
    writer.flush().await.map_err(TransportError::Io)?;
    Ok(())
}

/// Shared desktop→device envelope:
/// [4B total_len][4B frame_type][4B epoch][8B seq][4B stream_id]
/// [4B ciphertext_len][ciphertext][16B tag].
pub(crate) fn build_encrypted_frame(
    frame_type: u32,
    ciphertext: &Ciphertext,
    seq: u64,
    epoch: u32,
    stream_id: u32,
) -> Vec<u8> {
    let data_len = ciphertext.data.len() as u32;
    let total_len = 4 + 4 + 8 + 4 + 4 + ciphertext.data.len() + 16;
    let mut buf = Vec::with_capacity(4 + total_len);
    buf.extend_from_slice(&(total_len as u32).to_le_bytes());
    buf.extend_from_slice(&frame_type.to_le_bytes());
    buf.extend_from_slice(&epoch.to_le_bytes());
    buf.extend_from_slice(&seq.to_le_bytes());
    buf.extend_from_slice(&stream_id.to_le_bytes());
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(&ciphertext.data);
    buf.extend_from_slice(&ciphertext.tag);
    buf
}

/// Decrypt a video frame from the wire format.
pub fn decrypt_video_frame(
    frame: &crate::protocol::frame::Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
) -> Result<VideoFrameData, TransportError> {
    let seq = frame.seq;
    let stream_id = frame.stream_id;

    if !replay_guard.check(seq, stream_id, epoch) {
        let last = replay_guard.last_seq(stream_id, epoch);
        return Err(TransportError::Crypto(CryptoError::ReplayDetected(
            format!("seq {seq} <= last {last} on stream {stream_id} epoch {epoch}"),
        )));
    }

    let video = match &frame.payload {
        FramePayload::Video(v) => v.clone(),
        _ => return Err(TransportError::Connection("expected video frame".into())),
    };

    let ciphertext = Ciphertext {
        data: video.data.data,
        tag: video.data.tag,
    };
    let nonce = if epoch == 0 {
        Nonce::from_seq_and_stream(seq, VIDEO_STREAM_ID)
    } else {
        Nonce::from_epoch_seq_stream(epoch, seq, VIDEO_STREAM_ID)
    };
    let decrypted =
        decrypt(rx_key, &nonce, VIDEO_AAD, &ciphertext).map_err(TransportError::Crypto)?;

    Ok((
        seq,
        video.timestamp_us,
        video.width,
        video.height,
        video.is_keyframe,
        decrypted,
    ))
}

/// Decrypt one USB device→desktop Opus audio frame (ticket #87). Returns the
/// sealed `AudioFrame::encode()` plaintext; the caller validates/decodes it.
pub fn decrypt_audio_frame(
    frame: &Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
) -> Result<Vec<u8>, TransportError> {
    if frame.frame_type != FrameType::AudioFrame {
        return Err(TransportError::Connection("expected audio frame".into()));
    }
    decrypt_sealed(
        frame,
        rx_key,
        epoch,
        replay_guard,
        STREAM_ID_AUDIO,
        AUDIO_AAD,
    )
}

/// Decrypt one USB device→desktop capability report (ticket #87). Returns the
/// sealed `CapabilityNegotiation::encode()` plaintext.
pub fn decrypt_capabilities_frame(
    frame: &Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
) -> Result<Vec<u8>, TransportError> {
    if frame.frame_type != FrameType::CapabilityNegotiation {
        return Err(TransportError::Connection(
            "expected capability negotiation frame".into(),
        ));
    }
    decrypt_sealed(
        frame,
        rx_key,
        epoch,
        replay_guard,
        STREAM_ID_HANDSHAKE,
        CAPABILITIES_AAD,
    )
}

/// Decrypt one USB device→desktop video capability report (#101). Returns
/// the sealed `VideoCapabilities::encode()` plaintext (stream 0, caps AAD).
pub fn decrypt_video_capabilities_frame(
    frame: &Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
) -> Result<Vec<u8>, TransportError> {
    if frame.frame_type != FrameType::VideoCapabilities {
        return Err(TransportError::Connection(
            "expected video capabilities frame".into(),
        ));
    }
    decrypt_sealed(
        frame,
        rx_key,
        epoch,
        replay_guard,
        STREAM_ID_HANDSHAKE,
        CAPABILITIES_AAD,
    )
}

/// Decrypt one USB device→desktop identity report (#101). The payload is the
/// device's 16-hex discovery fingerprint; anything else fails closed.
pub fn decrypt_device_identity_frame(
    frame: &Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
) -> Result<String, TransportError> {
    if frame.frame_type != FrameType::DeviceIdentity {
        return Err(TransportError::Connection(
            "expected device identity frame".into(),
        ));
    }
    let plaintext = decrypt_sealed(
        frame,
        rx_key,
        epoch,
        replay_guard,
        STREAM_ID_HANDSHAKE,
        CAPABILITIES_AAD,
    )?;
    let fingerprint = std::str::from_utf8(&plaintext)
        .map_err(|_| TransportError::Protocol(ProtocolError::InvalidFrame("identity not UTF-8".into())))?;
    if !crate::discovery::is_discovery_fingerprint(fingerprint) {
        return Err(TransportError::Protocol(ProtocolError::InvalidFrame(
            "invalid device identity fingerprint".into(),
        )));
    }
    Ok(fingerprint.to_string())
}

/// Replay-check then open one sealed `Audio`/`Capabilities` payload.
fn decrypt_sealed(
    frame: &Frame,
    rx_key: &EncryptionKey,
    epoch: u32,
    replay_guard: &mut ReplayGuard,
    stream_id: u32,
    aad: &[u8],
) -> Result<Vec<u8>, TransportError> {
    if frame.stream_id != stream_id {
        return Err(TransportError::Connection(format!(
            "unexpected stream {} (want {stream_id})",
            frame.stream_id
        )));
    }
    if !replay_guard.check(frame.seq, stream_id, epoch) {
        let last = replay_guard.last_seq(stream_id, epoch);
        return Err(TransportError::Crypto(CryptoError::ReplayDetected(
            format!(
                "seq {} <= last {last} on stream {stream_id} epoch {epoch}",
                frame.seq
            ),
        )));
    }
    let ciphertext = match &frame.payload {
        FramePayload::Audio(c)
        | FramePayload::Capabilities(c)
        | FramePayload::VideoCapabilities(c)
        | FramePayload::DeviceIdentity(c) => c,
        _ => {
            return Err(TransportError::Connection(
                "expected sealed audio/capabilities payload".into(),
            ))
        }
    };
    let nonce = if epoch == 0 {
        Nonce::from_seq_and_stream(frame.seq, stream_id)
    } else {
        Nonce::from_epoch_seq_stream(epoch, frame.seq, stream_id)
    };
    decrypt(rx_key, &nonce, aad, ciphertext).map_err(TransportError::Crypto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_drops_control_characters() {
        assert_eq!(sanitize_display_name("bad\nhost\tname"), "badhostname");
        assert_eq!(sanitize_display_name("\u{0}evil"), "evil");
    }

    #[test]
    fn sanitize_keeps_short_printable_names() {
        assert_eq!(sanitize_display_name("workstation-42"), "workstation-42");
    }

    #[test]
    fn sanitize_boundary_64_bytes_exactly() {
        // Receiver rejects > 64 bytes: exactly 64 must pass untouched and 65
        // must truncate — otherwise devices silently drop the name while
        // every other test stays green.
        let at_limit = "n".repeat(64);
        assert_eq!(sanitize_display_name(&at_limit), at_limit);
        assert_eq!(sanitize_display_name(&"n".repeat(65)).len(), 64);
    }

    #[test]
    fn sanitize_truncates_ascii_at_64_bytes() {
        let long = "a".repeat(100);
        assert_eq!(sanitize_display_name(&long).len(), 64);
    }

    #[test]
    fn sanitize_truncates_multibyte_on_char_boundary() {
        // 65 × 'é' = 130 bytes; truncation must land on a char boundary ≤ 64.
        let long = "é".repeat(65);
        let out = sanitize_display_name(&long);
        assert!(out.len() <= SESSION_INFO_MAX_BYTES);
        assert!(
            out.len().is_multiple_of(2),
            "truncated inside a 2-byte char: {out:?}"
        );
        assert_eq!(out, "é".repeat(out.len() / 2));
    }

    #[test]
    fn display_name_falls_back_when_host_is_unusable() {
        assert_eq!(display_name_from(""), "OpenMirror Desktop");
        assert_eq!(display_name_from("   "), "OpenMirror Desktop");
        // Control-only hostname sanitizes to empty → fallback, never "".
        assert_eq!(display_name_from("\u{7}\u{b}\u{c}"), "OpenMirror Desktop");
        assert_eq!(display_name_from("  my-host  "), "my-host");
    }

    #[test]
    fn build_session_info_frame_uses_type_0x05_envelope() {
        let ct = Ciphertext {
            data: vec![0xAB; 19],
            tag: [0x22; 16],
        };
        let buf = build_session_info_frame(&ct, 1, 0);
        // [4B total_len][4B frame_type][4B epoch][8B seq][4B stream_id]…
        let total = u32::from_le_bytes(buf[0..4].try_into().unwrap());
        assert_eq!(buf.len(), 4 + total as usize, "total_len prefix mismatch");
        assert_eq!(
            u32::from_le_bytes(buf[4..8].try_into().unwrap()),
            SESSION_INFO_FRAME_TYPE,
            "frame type must be 0x05"
        );
        assert_eq!(
            u32::from_le_bytes(buf[8..12].try_into().unwrap()),
            0,
            "epoch"
        );
        assert_eq!(
            u64::from_le_bytes(buf[12..20].try_into().unwrap()),
            1,
            "seq"
        );
        assert_eq!(
            u32::from_le_bytes(buf[20..24].try_into().unwrap()),
            CONTROL_STREAM_ID,
            "stream id"
        );
        assert_eq!(
            u32::from_le_bytes(buf[24..28].try_into().unwrap()),
            19,
            "ciphertext_len must be tag-exclusive"
        );
        // Same bytes as a control frame would carry, only frame_type differs.
        let control = build_control_frame(&ct, 1, 0);
        assert_eq!(buf[0..4], control[0..4], "total_len identical");
        assert_eq!(
            buf[12..],
            control[12..],
            "everything after frame_type identical"
        );
    }

    #[tokio::test]
    async fn send_control_frame_propagates_rekey_threshold() {
        // F4③: crossing REKEY_THRESHOLD while sending must flip `rekeying`,
        // which `Transport::send_control` polls to run `do_rekey` — the old
        // `let _ = ks.record_tx_frame()` made epoch rotation unreachable.
        use crate::crypto::kdf::EncryptionKey;
        use crate::crypto::kex::SharedSecret;
        use crate::transport::key_state::{KeyState, REKEY_THRESHOLD};

        let state = Mutex::new(
            KeyState::from_derived(
                SharedSecret([7u8; 32]),
                EncryptionKey::from_bytes([9u8; 32]),
                EncryptionKey::from_bytes([8u8; 32]),
            )
            .unwrap(),
        );
        state.lock().await.force_tx_count(REKEY_THRESHOLD - 1);

        let (mut writer, _reader) = tokio::io::duplex(64 * 1024);
        send_control_frame(
            &mut writer,
            &crate::protocol::control::ControlEvent::Rekey(crate::protocol::control::RekeyEvent {
                new_epoch: 1,
            }),
            &state,
            0,
        )
        .await
        .unwrap();

        assert!(
            state.lock().await.rekeying,
            "threshold crossing must arm the rekey flag (F4③)"
        );
    }

    fn sealed(
        frame_type: FrameType,
        seq: u64,
        stream_id: u32,
        aad: &[u8],
        plaintext: &[u8],
    ) -> Frame {
        use crate::crypto::kdf::EncryptionKey;
        let key = EncryptionKey::from_bytes([5u8; 32]);
        let nonce = Nonce::from_seq_and_stream(seq, stream_id);
        let ciphertext = encrypt(&key, &nonce, aad, plaintext).unwrap();
        let payload = match frame_type {
            FrameType::AudioFrame => FramePayload::Audio(ciphertext),
            FrameType::VideoCapabilities => FramePayload::VideoCapabilities(ciphertext),
            FrameType::DeviceIdentity => FramePayload::DeviceIdentity(ciphertext),
            _ => FramePayload::Capabilities(ciphertext),
        };
        Frame {
            frame_type,
            seq,
            timestamp_us: 0,
            stream_id,
            payload,
        }
    }

    #[test]
    fn usb_audio_and_capabilities_decrypt_under_their_stream_aad() {
        use crate::crypto::kdf::EncryptionKey;
        use crate::protocol::continuity::{
            AudioFrame, CapabilityNegotiation, CAPABILITY_AUDIO, PROTOCOL_VERSION,
        };

        let key = EncryptionKey::from_bytes([5u8; 32]);
        let audio = AudioFrame {
            seq: 9,
            timestamp_us: 180_000,
            sample_rate_hz: crate::protocol::continuity::AUDIO_OPUS_SAMPLE_RATE_HZ,
            channels: 1,
            opus: vec![0x4F, 0x70, 0x75, 0x73],
        };
        let audio_plain = audio.encode().unwrap();
        let audio_frame = sealed(
            FrameType::AudioFrame,
            9,
            STREAM_ID_AUDIO,
            AUDIO_AAD,
            &audio_plain,
        );
        let mut guard = ReplayGuard::new();
        let got = decrypt_audio_frame(&audio_frame, &key, 0, &mut guard).unwrap();
        assert_eq!(AudioFrame::decode(&got).unwrap(), audio);
        // Same frame replayed is rejected before decryption.
        assert!(matches!(
            decrypt_audio_frame(&audio_frame, &key, 0, &mut guard),
            Err(TransportError::Crypto(CryptoError::ReplayDetected(_)))
        ));

        let caps = CapabilityNegotiation {
            protocol_version: PROTOCOL_VERSION,
            capabilities: CAPABILITY_AUDIO,
            display_name: "Android".into(),
        };
        let caps_plain = caps.encode().unwrap();
        let caps_frame = sealed(
            FrameType::CapabilityNegotiation,
            0,
            STREAM_ID_HANDSHAKE,
            CAPABILITIES_AAD,
            &caps_plain,
        );
        let mut guard = ReplayGuard::new();
        let got = decrypt_capabilities_frame(&caps_frame, &key, 0, &mut guard).unwrap();
        assert_eq!(CapabilityNegotiation::decode(&got).unwrap(), caps);
    }

    #[test]
    fn usb_video_capabilities_and_identity_decrypt_under_caps_aad() {
        use crate::crypto::kdf::EncryptionKey;
        use crate::protocol::continuity::{VideoCapabilities, VideoCodecSupport};

        let key = EncryptionKey::from_bytes([5u8; 32]);
        let caps = VideoCapabilities {
            codecs: vec![VideoCodecSupport {
                codec: crate::protocol::continuity::VIDEO_CODEC_H264,
                max_width: 1920,
                max_height: 1080,
                max_fps: 30,
                min_bitrate_kbps: 1_000,
                max_bitrate_kbps: 8_000,
            }],
        };
        let caps_frame = sealed(
            FrameType::VideoCapabilities,
            0,
            STREAM_ID_HANDSHAKE,
            CAPABILITIES_AAD,
            &caps.encode().unwrap(),
        );
        let id_frame = sealed(
            FrameType::DeviceIdentity,
            1,
            STREAM_ID_HANDSHAKE,
            CAPABILITIES_AAD,
            b"0011223344556677",
        );
        let mut guard = ReplayGuard::new();
        let got = decrypt_video_capabilities_frame(&caps_frame, &key, 0, &mut guard).unwrap();
        assert_eq!(VideoCapabilities::decode(&got).unwrap(), caps);
        assert_eq!(
            decrypt_device_identity_frame(&id_frame, &key, 0, &mut guard).unwrap(),
            "0011223344556677"
        );
        // Replaying the identity frame on the same stream is rejected.
        assert!(decrypt_device_identity_frame(&id_frame, &key, 0, &mut guard).is_err());

        let bad = sealed(
            FrameType::DeviceIdentity,
            2,
            STREAM_ID_HANDSHAKE,
            CAPABILITIES_AAD,
            b"not-a-fingerprint",
        );
        assert!(decrypt_device_identity_frame(&bad, &key, 0, &mut guard).is_err());

        // Wrong stream/AAD fails closed for identity.
        let wrong = sealed(
            FrameType::DeviceIdentity,
            3,
            STREAM_ID_AUDIO,
            AUDIO_AAD,
            b"0011223344556677",
        );
        assert!(decrypt_device_identity_frame(&wrong, &key, 0, &mut guard).is_err());

        let ct = Ciphertext {
            data: vec![0xAB; 11],
            tag: [0x44; 16],
        };
        let buf = build_video_settings_frame(&ct, 7, 0);
        assert_eq!(
            u32::from_le_bytes(buf[4..8].try_into().unwrap()),
            crate::protocol::continuity::FRAME_TYPE_VIDEO_SETTINGS
        );
        assert_eq!(buf[8..12], 0u32.to_le_bytes());
        assert_eq!(u64::from_le_bytes(buf[12..20].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(buf[20..24].try_into().unwrap()), 2);
    }

    #[test]
    fn abr_feedback_frame_uses_control_envelope_type_0x0f() {
        let ct = Ciphertext {
            data: vec![0xAB; 12],
            tag: [0x44; 16],
        };
        let buf = build_abr_feedback_frame(&ct, 3, 0);
        let total = u32::from_le_bytes(buf[0..4].try_into().unwrap());
        assert_eq!(buf.len(), 4 + total as usize);
        assert_eq!(
            u32::from_le_bytes(buf[4..8].try_into().unwrap()),
            FRAME_TYPE_ABR_FEEDBACK
        );
        assert_eq!(u64::from_le_bytes(buf[12..20].try_into().unwrap()), 3);
        assert_eq!(
            u32::from_le_bytes(buf[20..24].try_into().unwrap()),
            CONTROL_STREAM_ID
        );
        assert_eq!(
            u32::from_le_bytes(buf[24..28].try_into().unwrap()),
            12,
            "ciphertext_len is tag-exclusive"
        );
    }
}
