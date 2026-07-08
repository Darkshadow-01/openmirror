# OpenMirror Wire Protocol v0.1

## Transport

- **USB**: Raw TCP over ADB forwarded socket (`adb forward tcp:7100 localabstract:openmirror`)
- **WiFi** (Phase 5): QUIC, streams for video/control/heartbeat
- **WAN** (Year 2): QUIC via relay server

## Frame Format

Frames are length-prefixed bincode-serialized structs:

```
┌────────────────────────────────────┐
│ u32 LE length (4 bytes)            │
├────────────────────────────────────┤
│ bincode-serialized Frame struct    │
└────────────────────────────────────┘
```

Frame struct fields:

| Field | Type | Description |
|-------|------|-------------|
| `version` | `u32` | Protocol version (currently 1) |
| `frame_type` | `u8` | Tagged enum variant |
| `seq` | `u64` | Monotonically increasing sequence number |
| `timestamp_us` | `u64` | Microseconds since session start |
| `stream_id` | `u32` | Multiplexed stream identifier |
| `payload` | — | Tagged enum (see below) |

Frame types: `0x01=Handshake`, `0x02=VideoFrame`, `0x03=ControlEvent`, `0x04=Heartbeat`, `0x05=Error`

## Payloads

### HandshakePayload

Serialized in initial handshake frames (plaintext before encryption).

| Field | Type | Description |
|-------|------|-------------|
| `version` | `u32` | Protocol version |
| `public_key` | `[u8; 32]` | X25519 public key |
| `capabilities` | `u32` | Bitflag capabilities |
| `device_info` | `String` | Device model/OS info |
| `session_id` | `String` | Random session identifier |

Capability flags: `0x01=Video`, `0x02=Control`, `0x04=Audio`, `0x08=H265`, `0x10=AdaptiveBitrate`, `0x20=SasVerification`, `0x40=Recording`, `0x80=ReadOnly`

### VideoFrame

| Field | Type | Description |
|-------|------|-------------|
| `seq` | `u64` | Frame sequence number |
| `timestamp_us` | `u64` | Capture timestamp |
| `codec` | `u8` | 0=H.264, 1=H.265 |
| `is_keyframe` | `bool` | Keyframe indicator |
| `width` | `u32` | Frame width in pixels |
| `height` | `u32` | Frame height in pixels |
| `data` | `Ciphertext` | Encoded video data |

### ControlEvent

| Variant | Fields |
|---------|--------|
| Touch | `action` (u8), `x` (u32), `y` (u32), `pointer_id` (u32) |
| Key | `action` (u8), `key_code` (i32), `meta_state` (u32) |
| Scroll | `x` (i32), `y` (i32), `hscroll` (i32), `vscroll` (i32) |
| Text | `text` (String) |
| Rotate | `rotation` (u32) |

Action values: 0=Down, 1=Up, 2=Move, 3=Cancel

### Heartbeat

| Field | Type | Description |
|-------|------|-------------|
| `seq` | `u64` | Heartbeat sequence |
| `timestamp_us` | `u64` | Heartbeat timestamp |
| `remb_bps` | `Option<u64>` | Receiver Estimated Max Bitrate |
| `fraction_lost` | `u8` | Fraction of packets lost (0–255) |
| `cumulative_lost` | `u32` | Cumulative lost packets |
| `highest_seq` | `u32` | Highest received sequence |

### Error

| Field | Type | Description |
|-------|------|-------------|
| `code` | `u32` | Error code |
| `message` | `String` | Human-readable description |

## Handshake

1. Desktop opens TCP connection
2. Desktop sends `Frame { payload: Handshake(HandshakePayload { desktop_pubkey, caps }) }` (plaintext)
3. Device sends `Frame { payload: Handshake(HandshakePayload { device_pubkey, caps, accepted_caps }) }` (plaintext)
4. Both compute ECDH shared secret → HKDF-SHA256 session keys
5. All subsequent frames encrypted with ChaCha20-Poly1305

## Encryption

| Parameter | Value |
|-----------|-------|
| AEAD | ChaCha20-Poly1305 (IETF, 12B nonce, 16B tag) |
| Key exchange | X25519 ECDH via x25519-dalek |
| KDF | HKDF-SHA256 via ring (salt + extract + expand) |
| Nonce | `[8B seq BE || 4B stream_id BE]` (12 bytes total) |
| Keys | Two derived: `d2s` (desktop→device), `s2d` (device→desktop) |
| Ciphertext | Stored as `{ data: Vec<u8>, tag: [u8; 16] }` |

Ciphertext frames use `encrypt_with_seq` / `decrypt_with_seq`, which construct the nonce automatically from the frame's `seq` and `stream_id` fields.

## Replay Protection

Each endpoint maintains a monotonic sequence counter. Frames with duplicate or lower sequence numbers are rejected after decryption.

## Versioning

- Current: 1 (`PROTOCOL_VERSION` in source)
- Protocol version in every frame header
- Backward compatible for 2 major versions
