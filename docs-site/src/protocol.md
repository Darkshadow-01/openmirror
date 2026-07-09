# OpenMirror Wire Protocol v1.0

## Overview

OpenMirror uses a binary wire protocol for real-time screen mirroring. All frames are encrypted using ChaCha20-Poly1305 AEAD after key exchange via X25519 ECDH.

## Frame Format

All frames share a common header:

```
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|    Frame Type |                   Sequence Number              |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                                                               |
+                      Timestamp (microseconds)                 +
|                                                               |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                        Stream ID                              |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                      Payload Length                           |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                      Payload (encrypted)                      |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                      Auth Tag (16 bytes)                      |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

## Frame Types

| Type | ID | Description |
|------|-----|-------------|
| Handshake | 0x01 | Key exchange and session setup |
| VideoFrame | 0x02 | H.264 encoded video frame |
| ControlEvent | 0x03 | Touch, key, scroll input |
| Heartbeat | 0x04 | Connection keepalive with stats |
| Error | 0x05 | Error notification |
| AudioFrame | 0x06 | Opus encoded audio frame |

## Stream IDs

| Stream | ID | Direction |
|--------|-----|-----------|
| Video | 1 | Device → Desktop |
| Control | 2 | Desktop → Device |
| Audio | 3 | Device → Desktop |
| Heartbeat | 4 | Bidirectional |

## Handshake (0x01)

### Key Exchange

1. Desktop generates X25519 keypair
2. Desktop sends: `[4B len=32][32B pubkey]`
3. Device generates X25519 keypair
4. Device sends: `[4B len=32][32B pubkey]`
5. Both compute shared secret via ECDH
6. Both derive session keys via HKDF-SHA256:
   - `device_to_desktop_key` (video/audio)
   - `desktop_to_device_key` (control)
7. Both compute SAS fingerprint (6 BIP39 words)

### Session Keys

```
shared_secret = X25519(private_key, peer_public_key)
session_key = HKDF-SHA256(shared_secret, "openmirror-session", 32)
device_to_desktop_key = HKDF-SHA256(session_key, "d2s", 32)
desktop_to_device_key = HKDF-SHA256(session_key, "s2d", 32)
```

## VideoFrame (0x02)

### Payload Structure

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|        Width (pixels)         |       Height (pixels)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Presentation Timestamp (us)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|    Codec     |Key|         NAL Data Length
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    NAL Data (H.264 Annex B)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

### Fields

- **Width/Height**: Frame dimensions in pixels
- **Presentation Timestamp**: Microseconds since session start
- **Codec**: 0 = H.264
- **Keyframe**: 1 = keyframe, 0 = non-keyframe
- **NAL Data**: H.264 NAL units (SPS/PPS prepended to keyframes)

## AudioFrame (0x06)

### Payload Structure

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Presentation Timestamp (us)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|    Codec     |        Sample Rate        |    Channels
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Opus Frame Data
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

### Fields

- **Presentation Timestamp**: Microseconds since session start
- **Codec**: 1 = Opus
- **Sample Rate**: 44100 Hz
- **Channels**: 1 (mono)
- **Opus Frame Data**: Encoded audio (20ms frames)

## ControlEvent (0x03)

### Touch Event

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|     Action    |                 X Coordinate
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                 Y Coordinate
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

Actions: 0 = Down, 1 = Move, 2 = Up, 3 = Cancel

### Key Event

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|     Action    |                 Keycode
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

Actions: 0 = Down, 1 = Up

### Scroll Event

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                 Horizontal Scroll
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                 Vertical Scroll
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

## Heartbeat (0x04)

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Sequence Number
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Timestamp (us)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    REMB Bitrate (bps)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|  Fraction Lost  |              Cumulative Lost
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Highest Sequence
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

## Error (0x05)

```
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Error Code
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Error Message (UTF-8)
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

## Encryption

### Algorithm

- **Key Exchange**: X25519 ECDH
- **Key Derivation**: HKDF-SHA256
- **Encryption**: ChaCha20-Poly1305 AEAD

### Nonce Construction

```
nonce = concat(sequence_number[8 bytes], stream_id[4 bytes])
```

### Associated Data (AAD)

```
AAD = "openmirror-video" | "openmirror-audio" | "openmirror-control"
```

## Versioning

- Protocol version: 1.0
- Frame type range: 0x01-0x0F (reserved for future use)
- Backward compatible changes: new frame types, optional fields
- Breaking changes: new protocol version number
