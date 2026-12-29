// Phase 2b/2e LAN framing: the Android `kwik` peer contract
// (`docs/PHASE_2_LAN_PROTOCOL.md` §3.2).
//
// Every peer-initiated bidirectional QUIC stream starts with one channel byte
// (`0` handshake, then data channels `1..=6`). Data streams carry
// `[4B LE len][envelope]` frames where envelope is the USB layout:
// [4B frame_type][4B epoch][8B seq][4B channel][4B ct_len][ct][16B tag].
// Payloads stay AEAD-sealed with the session s2d/d2s key, nonce
// `Nonce::from_seq_and_stream(seq, channel)` and per-channel AAD
// `openmirror-lan-v1:<channel>` even inside QUIC TLS. Epoch is fixed at 0:
// a transport transition opens a new QUIC connection.
//
// Stream 0 after the raw pubkey exchange carries plaintext capability /
// heartbeat / handoff-ack frames: `[4B LE len][4B frame_type][payload]`.

use crate::crypto::aead::{decrypt, encrypt, Ciphertext, Nonce};
use crate::crypto::kdf::EncryptionKey;
use crate::error::{CryptoError, ProtocolError, TransportError};
use crate::protocol::continuity::{
    STREAM_ID_AUDIO, STREAM_ID_CLIPBOARD, STREAM_ID_FILE_TRANSFER, STREAM_ID_INPUT_CONTROL,
    STREAM_ID_NOTIFICATIONS, STREAM_ID_VIDEO,
};
use crate::protocol::replay_guard::ReplayGuard;
use crate::transport::common::build_encrypted_frame;
use bytes::{Buf, BytesMut};

/// Largest LAN frame body accepted, matching Android `LAN_MAX_FRAME_BYTES`.
/// A file chunk is 256 KiB plus envelope; the cap also bounds hostile lengths
/// before allocation.
pub const MAX_ENVELOPE_BYTES: usize = 4 * 1024 * 1024;

/// Envelope bytes before the ciphertext: total_len, frame_type, epoch, seq,
/// stream_id and ciphertext_len.
const HEADER_LEN: usize = 4 + 4 + 4 + 8 + 4 + 4;
const TAG_LEN: usize = 16;
const MIN_FRAME_LEN: usize = HEADER_LEN + TAG_LEN;
const MAX_BUFFER_BYTES: usize = MAX_ENVELOPE_BYTES * 2;

/// A parsed, still-encrypted LAN stream frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub frame_type: u32,
    pub epoch: u32,
    pub seq: u64,
    pub stream_id: u32,
    pub ciphertext: Ciphertext,
}

fn invalid(message: impl Into<String>) -> ProtocolError {
    ProtocolError::InvalidFrame(message.into())
}

/// Channel table pinned by the Phase 2e Android runtime.
pub fn is_data_channel(channel: u32) -> bool {
    matches!(
        channel,
        STREAM_ID_VIDEO
            | STREAM_ID_AUDIO
            | STREAM_ID_INPUT_CONTROL
            | STREAM_ID_CLIPBOARD
            | STREAM_ID_NOTIFICATIONS
            | STREAM_ID_FILE_TRANSFER
    )
}

/// Per-channel AEAD associated data, byte-identical to Android `lanAad`.
pub fn lan_aad(channel: u32) -> Vec<u8> {
    format!("openmirror-lan-v1:{channel}").into_bytes()
}

fn read_u32(bytes: &[u8], off: &mut usize) -> Result<u32, ProtocolError> {
    if bytes.len().saturating_sub(*off) < 4 {
        return Err(invalid("truncated envelope"));
    }
    let value = u32::from_le_bytes(bytes[*off..*off + 4].try_into().unwrap());
    *off += 4;
    Ok(value)
}

fn read_u64(bytes: &[u8], off: &mut usize) -> Result<u64, ProtocolError> {
    if bytes.len().saturating_sub(*off) < 8 {
        return Err(invalid("truncated envelope"));
    }
    let value = u64::from_le_bytes(bytes[*off..*off + 8].try_into().unwrap());
    *off += 8;
    Ok(value)
}

/// Strict parse of one complete envelope. Rejects truncation, trailing bytes,
/// inconsistent lengths, oversized frames and nonzero epochs (QUIC opens fresh
/// keys per connection instead of rekeying in place).
pub fn parse_envelope(bytes: &[u8]) -> Result<Envelope, ProtocolError> {
    if bytes.len() < MIN_FRAME_LEN {
        return Err(invalid("truncated envelope"));
    }
    let mut off = 0;
    let total_len = read_u32(bytes, &mut off)? as usize;
    if total_len > MAX_ENVELOPE_BYTES {
        return Err(ProtocolError::FrameTooLarge(total_len));
    }
    if total_len != bytes.len() - 4 {
        return Err(invalid("envelope total_len mismatch"));
    }
    let frame_type = read_u32(bytes, &mut off)?;
    let epoch = read_u32(bytes, &mut off)?;
    let seq = read_u64(bytes, &mut off)?;
    let stream_id = read_u32(bytes, &mut off)?;
    let ciphertext_len = read_u32(bytes, &mut off)? as usize;
    if ciphertext_len + HEADER_LEN + TAG_LEN != bytes.len() {
        return Err(invalid("envelope ciphertext length mismatch"));
    }
    let data = bytes[HEADER_LEN..HEADER_LEN + ciphertext_len].to_vec();
    let tag: [u8; TAG_LEN] = bytes[HEADER_LEN + ciphertext_len..]
        .try_into()
        .map_err(|_| invalid("truncated envelope tag"))?;
    Ok(Envelope {
        frame_type,
        epoch,
        seq,
        stream_id,
        ciphertext: Ciphertext::new(data, tag),
    })
}

/// Incremental envelope decoder for one data-channel receive stream.
pub struct EnvelopeDecoder {
    buf: BytesMut,
}

impl EnvelopeDecoder {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::with_capacity(8192),
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        if self.buf.len() + data.len() > MAX_BUFFER_BYTES {
            tracing::warn!("[quic] frame buffer exceeded cap, dropping buffered bytes");
            self.buf.clear();
        }
        self.buf.extend_from_slice(data);
    }

    pub fn next_frame(&mut self) -> Result<Option<Envelope>, ProtocolError> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let total_len = (&self.buf[..4]).get_u32_le() as usize;
        if total_len > MAX_ENVELOPE_BYTES {
            return Err(ProtocolError::FrameTooLarge(total_len));
        }
        let frame_len = 4 + total_len;
        if self.buf.len() < frame_len {
            return Ok(None);
        }
        let frame = self.buf.split_to(frame_len);
        Ok(Some(parse_envelope(&frame)?))
    }
}

impl Default for EnvelopeDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Encrypt one plaintext message into a LAN data-channel frame.
pub fn seal_frame(
    frame_type: u32,
    seq: u64,
    channel: u32,
    key: &EncryptionKey,
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if !is_data_channel(channel) {
        return Err(CryptoError::EncryptionFailed);
    }
    let nonce = Nonce::from_seq_and_stream(seq, channel);
    let ciphertext = encrypt(key, &nonce, &lan_aad(channel), plaintext)?;
    Ok(build_encrypted_frame(
        frame_type,
        &ciphertext,
        seq,
        0,
        channel,
    ))
}

/// Replay-check and decrypt one data-channel envelope. Fails closed on any
/// mismatch, including an envelope whose stream_id disagrees with the channel
/// the QUIC stream announced.
pub fn open_frame(
    envelope: &Envelope,
    expected_channel: u32,
    key: &EncryptionKey,
    replay_guard: &mut ReplayGuard,
) -> Result<Vec<u8>, TransportError> {
    if envelope.epoch != 0 {
        return Err(TransportError::Connection(
            "QUIC envelope carried a nonzero epoch".into(),
        ));
    }
    if !is_data_channel(envelope.stream_id) || envelope.stream_id != expected_channel {
        return Err(TransportError::Connection(format!(
            "QUIC envelope stream {} does not match channel {expected_channel}",
            envelope.stream_id
        )));
    }
    if !replay_guard.check(envelope.seq, envelope.stream_id, envelope.epoch) {
        return Err(TransportError::Crypto(CryptoError::ReplayDetected(
            format!(
                "seq {} replayed on QUIC stream {}",
                envelope.seq, envelope.stream_id
            ),
        )));
    }
    let nonce = Nonce::from_seq_and_stream(envelope.seq, envelope.stream_id);
    let aad = lan_aad(envelope.stream_id);
    decrypt(key, &nonce, &aad, &envelope.ciphertext).map_err(TransportError::Crypto)
}

/// Encode a plaintext stream-0 frame: `[4B LE len][4B frame_type][payload]`.
pub fn encode_plain_frame(frame_type: u32, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let body_len = 4 + payload.len();
    if body_len > MAX_ENVELOPE_BYTES {
        return Err(ProtocolError::FrameTooLarge(body_len));
    }
    let mut out = Vec::with_capacity(4 + body_len);
    out.extend_from_slice(&(body_len as u32).to_le_bytes());
    out.extend_from_slice(&frame_type.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Incremental decoder for plaintext stream-0 post-handshake frames.
pub struct PlainFrameDecoder {
    buf: BytesMut,
}

impl PlainFrameDecoder {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::with_capacity(256),
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        if self.buf.len() + data.len() > MAX_BUFFER_BYTES {
            tracing::warn!("[quic] handshake stream buffer exceeded cap");
            self.buf.clear();
        }
        self.buf.extend_from_slice(data);
    }

    pub fn next_frame(&mut self) -> Result<Option<(u32, Vec<u8>)>, ProtocolError> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        let len = (&self.buf[..4]).get_u32_le() as usize;
        if !(4..=MAX_ENVELOPE_BYTES).contains(&len) {
            return Err(ProtocolError::FrameTooLarge(len));
        }
        if self.buf.len() < 4 + len {
            return Ok(None);
        }
        let mut frame = self.buf.split_to(4 + len);
        frame.advance(4);
        let frame_type = (&frame[..4]).get_u32_le();
        Ok(Some((frame_type, frame[4..].to_vec())))
    }
}

impl Default for PlainFrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> EncryptionKey {
        EncryptionKey::from_bytes([byte; 32])
    }

    #[test]
    fn aad_channel_constant_matches_android() {
        assert_eq!(lan_aad(0), b"openmirror-lan-v1:0");
        assert_eq!(lan_aad(3), b"openmirror-lan-v1:3");
        assert_eq!(lan_aad(6), b"openmirror-lan-v1:6");
    }

    #[test]
    fn envelope_is_android_build_lan_frame_layout() {
        let sealed = seal_frame(0x0E, 0, 2, &key(2), b"heartbeat").unwrap();
        // [4B total_len][4B type][4B epoch][8B seq][4B channel]
        // [4B ct_len][ct][16B tag], same bytes Android `buildLanFrame` +
        // `writeLanFrame` produce for channel 2.
        let total = u32::from_le_bytes(sealed[0..4].try_into().unwrap()) as usize;
        assert_eq!(sealed.len(), 4 + total);
        assert_eq!(u32::from_le_bytes(sealed[4..8].try_into().unwrap()), 0x0E);
        assert_eq!(u32::from_le_bytes(sealed[8..12].try_into().unwrap()), 0);
        assert_eq!(u64::from_le_bytes(sealed[12..20].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(sealed[20..24].try_into().unwrap()), 2);
        let ct_len = u32::from_le_bytes(sealed[24..28].try_into().unwrap()) as usize;
        assert_eq!(ct_len, 9);
        assert_eq!(sealed.len(), 28 + ct_len + 16);
    }

    #[test]
    fn seal_parse_open_round_trip() {
        let bytes = seal_frame(0x07, 9, 5, &key(1), b"notification").unwrap();
        let envelope = parse_envelope(&bytes).unwrap();
        assert_eq!(envelope.frame_type, 0x07);
        assert_eq!(envelope.epoch, 0);
        assert_eq!(envelope.seq, 9);
        assert_eq!(envelope.stream_id, 5);
        assert_eq!(
            open_frame(&envelope, 5, &key(1), &mut ReplayGuard::new()).unwrap(),
            b"notification"
        );
    }

    #[test]
    fn handshake_stream_is_not_a_data_channel() {
        assert!(!is_data_channel(0));
        assert!(is_data_channel(1));
        assert!(is_data_channel(6));
        assert!(!is_data_channel(7));
        assert!(seal_frame(0x03, 0, 0, &key(1), b"x").is_err());
    }

    #[test]
    fn decoder_handles_split_frames_and_concatenation() {
        let a = seal_frame(0x06, 0, 2, &key(2), b"a").unwrap();
        let b = seal_frame(0x06, 1, 2, &key(2), b"b").unwrap();
        let mut decoder = EnvelopeDecoder::new();
        decoder.feed(&a[..7]);
        assert!(decoder.next_frame().unwrap().is_none());
        decoder.feed(&a[7..]);
        decoder.feed(&b);
        assert_eq!(decoder.next_frame().unwrap().unwrap().seq, 0);
        assert_eq!(decoder.next_frame().unwrap().unwrap().seq, 1);
        assert!(decoder.next_frame().unwrap().is_none());
    }

    #[test]
    fn plain_frame_decoder_round_trips_and_bounds_lengths() {
        let bytes = encode_plain_frame(0x0E, b"ping").unwrap();
        let mut decoder = PlainFrameDecoder::new();
        decoder.feed(&bytes[..5]);
        assert!(decoder.next_frame().unwrap().is_none());
        decoder.feed(&bytes[5..]);
        assert_eq!(
            decoder.next_frame().unwrap().unwrap(),
            (0x0E, b"ping".to_vec())
        );

        let mut bad = PlainFrameDecoder::new();
        bad.feed(&3u32.to_le_bytes());
        assert!(bad.next_frame().is_err());
        let mut huge = PlainFrameDecoder::new();
        huge.feed(&((MAX_ENVELOPE_BYTES as u32) + 1).to_le_bytes());
        assert!(huge.next_frame().is_err());
    }

    #[test]
    fn trailing_and_truncated_bytes_fail_closed() {
        let bytes = seal_frame(0x03, 0, 3, &key(3), b"touch").unwrap();
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(parse_envelope(&trailing).is_err());
        assert!(parse_envelope(&bytes[..bytes.len() - 1]).is_err());
        assert!(parse_envelope(&bytes[..4]).is_err());
    }

    #[test]
    fn plaintext_bytes_are_not_a_valid_envelope() {
        assert!(parse_envelope(b"openmirror plaintext frame").is_err());
        let mut decoder = EnvelopeDecoder::new();
        decoder.feed(b"openmirror plaintext frame");
        assert!(decoder.next_frame().is_err());
    }

    #[test]
    fn oversized_length_prefix_is_rejected_before_allocation() {
        let mut bytes = (MAX_ENVELOPE_BYTES as u32 + 1).to_le_bytes().to_vec();
        bytes.resize(MIN_FRAME_LEN, 0);
        assert!(matches!(
            parse_envelope(&bytes),
            Err(ProtocolError::FrameTooLarge(_))
        ));
    }

    #[test]
    fn duplicate_and_out_of_order_seq_are_rejected() {
        let mut guard = ReplayGuard::new();
        let first = parse_envelope(&seal_frame(0x03, 0, 3, &key(4), b"a").unwrap()).unwrap();
        let replay = first.clone();
        assert!(open_frame(&first, 3, &key(4), &mut guard).is_ok());
        assert!(matches!(
            open_frame(&replay, 3, &key(4), &mut guard),
            Err(TransportError::Crypto(CryptoError::ReplayDetected(_)))
        ));
        let stale = parse_envelope(&seal_frame(0x03, 0, 3, &key(4), b"b").unwrap()).unwrap();
        assert!(open_frame(&stale, 3, &key(4), &mut guard).is_err());
    }

    #[test]
    fn tampered_header_and_ciphertext_fail_authentication() {
        let bytes = seal_frame(0x0E, 1, 4, &key(5), b"heartbeat").unwrap();

        let mut tampered = bytes.clone();
        // channel/stream_id sits at offset 4+4+4+8 = 20.
        tampered[20] ^= 0xFF;
        assert!(parse_envelope(&tampered)
            .ok()
            .and_then(|env| {
                open_frame(&env, env.stream_id, &key(5), &mut ReplayGuard::new()).ok()
            })
            .is_none());

        let mut tampered = bytes;
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(open_frame(
            &parse_envelope(&tampered).unwrap(),
            4,
            &key(5),
            &mut ReplayGuard::new()
        )
        .is_err());
    }

    #[test]
    fn stream_id_mismatch_and_wrong_channel_key_fail() {
        let env = parse_envelope(&seal_frame(0x06, 0, 2, &key(6), b"audio").unwrap()).unwrap();
        assert!(open_frame(&env, 3, &key(6), &mut ReplayGuard::new()).is_err());
        // Same key, same seq, but seal for channel 2 must not open on channel 3
        // because the AAD and nonce bind the channel.
        let wrong = parse_envelope(&seal_frame(0x06, 0, 3, &key(6), b"audio").unwrap()).unwrap();
        assert!(open_frame(&wrong, 2, &key(6), &mut ReplayGuard::new()).is_err());
    }

    #[test]
    fn nonzero_epoch_fails_closed() {
        let bytes = seal_frame(0x03, 0, 3, &key(6), b"x").unwrap();
        let mut envelope = parse_envelope(&bytes).unwrap();
        envelope.epoch = 1;
        assert!(open_frame(&envelope, 3, &key(6), &mut ReplayGuard::new()).is_err());
    }
}
