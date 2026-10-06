// Shared transport logic used by both USB (encrypted_stream) and WiFi (QUIC).
//
// Eliminates ~100 lines of duplication between the two transports.

use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use crate::crypto::kdf::EncryptionKey;
use crate::error::{CryptoError, ProtocolError, TransportError};
use crate::protocol::control::ControlEvent;
use crate::protocol::frame::FramePayload;
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::key_state::KeyState;
use crate::transport::VideoFrameData;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

pub const CONTROL_STREAM_ID: u32 = 2;
pub const VIDEO_STREAM_ID: u32 = 1;
pub const PUBKEY_LEN: usize = 32;
pub const CONTROL_AAD: &[u8] = b"openmirror-control";
const VIDEO_AAD: &[u8] = b"openmirror-video";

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
        let _ = ks.record_tx_frame();
        (nonce, key, epoch)
    };

    let ciphertext =
        encrypt(&tx_key, &nonce, CONTROL_AAD, &plaintext).map_err(TransportError::Crypto)?;

    let buf = build_control_frame(&ciphertext, seq, epoch);
    writer
        .write_all(&buf)
        .await
        .map_err(TransportError::Io)?;
    writer.flush().await.map_err(TransportError::Io)?;
    Ok(())
}

/// Build the binary wire frame for an encrypted control event.
fn build_control_frame(ciphertext: &Ciphertext, seq: u64, epoch: u32) -> Vec<u8> {
    let frame_type: u32 = 0x03;
    let stream_id: u32 = CONTROL_STREAM_ID;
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
    let decrypted = decrypt(rx_key, &nonce, VIDEO_AAD, &ciphertext).map_err(TransportError::Crypto)?;

    Ok((
        seq,
        video.timestamp_us,
        video.width,
        video.height,
        video.is_keyframe,
        decrypted,
    ))
}
