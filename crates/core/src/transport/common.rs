// Shared transport logic used by both USB (encrypted_stream) and WiFi (QUIC).
//
// Eliminates ~100 lines of duplication between the two transports.

use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use crate::crypto::kdf::EncryptionKey;
use crate::error::{CryptoError, ProtocolError, TransportError};
use crate::protocol::continuity::FRAME_TYPE_CONTROL_EVENT;
/// G1: envelope frame type carrying the desktop display name (plaintext is the
/// name itself, encrypted under the control key). Re-exported from the
/// protocol module; devices that predate it ignore unknown frame types.
pub use crate::protocol::continuity::SESSION_INFO_FRAME_TYPE;
use crate::protocol::control::ControlEvent;
use crate::protocol::frame::{FramePayload, SESSION_INFO_MAX_BYTES};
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
    build_encrypted_frame(
        FRAME_TYPE_CONTROL_EVENT,
        ciphertext,
        seq,
        epoch,
        CONTROL_STREAM_ID,
    )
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
}
