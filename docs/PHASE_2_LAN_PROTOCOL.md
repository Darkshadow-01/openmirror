# Phase 2 — Wireless LAN (QUIC) & Continuity Wire Specification

Status: **Specification only — backend QUIC/mDNS/continuity commands and events are not implemented yet (desktop UI controls are gated behind `get_capabilities`)**

## 1. mDNS Discovery (`_openmirror._tcp.local`)

- **Default LAN port**: `7200` (configurable per saved endpoint)
- **TXT records**:
  - `v`: protocol version (`2`)
  - `plat`: `android` | `ios`
  - `fp`: truncated SHA-256 hex fingerprint of the device's X25519 identity key
  - `caps`: comma-separated capabilities (`video`, `audio`, `control`, `clip`, `notif`, `file`)
- **Trust rule**: TOFU on first pairing with 6-word/6-digit SAS verification. Reconnects verify the peer's public key silently against the OS keychain (`KWallet` / `Secret Service` / `Credential Manager` / `Keychain`).

## 2. Seamless USB ↔ LAN Handoff State Machine

```text
idle ──► usb_active ──(USB unplugged + LAN reachable)──► lan_fallback
             ▲                                                │
             └────────(USB plugged + SAS/key match)───────────┘
                     (promoting_usb → usb_active)
```

- Preserves the active session ID and never drops the desktop mirror window.
- When both transports exist, USB is preferred for lowest latency (≤ 15 ms P50 vs ≤ 55 ms LAN).
- Re-keying uses fresh ephemeral X25519 secrets on transport transition; plaintext frames are rejected at the type boundary.

## 3. Dedicated QUIC Streams (Zero Head-of-Line Blocking)

| Stream ID | Type | Direction | Payload |
|---|---|---|---|
| `0` | Handshake & Control | Bidirectional | X25519 KEX, `SESSION_INFO`, ABR hints, handoff ack |
| `1` | Video | Device → Desktop | H.264 / H.265 NAL units, CBR, 0 B-frames, adaptive 1–25 Mbps |
| `2` | Audio | Device → Desktop | Opus 48 kHz, 20 ms frames, 20 ms jitter buffer |
| `3` | Input Control | Desktop → Device | Touch/key/keycode/scroll/nav (blocked until SAS verified) |
| `4` | Clipboard | Bidirectional | UTF-8 text or PNG digest + payload + SHA-256 echo-loop guard |
| `5` | Notifications | Bidirectional | Notification payload (`appName`, `title`, `body`, `supportsQuickReply`) + reply frame |
| `6+` | File Transfer | Bidirectional | Chunked (`256 KiB` default), resumable, SHA-256 verified, background priority |

## 4. Continuity Safeguards

- **Clipboard echo-loop guard**: Both peers compute `SHA-256(utf8(payload))`. Incoming payloads matching `lastClipboardHash` are ignored and never re-broadcast.
- **Clipboard privacy**: History is strictly volatile (RAM only, never written to SQLite). Pausing stops both read and write sync immediately.
- **Notification privacy**: Mirrored notifications are volatile in-memory only; forwarding to OS notifications requires explicit user permission (`Notification.requestPermission()` / XDG portal).
- **File transfer isolation**: Chunked file transfers run on background QUIC streams with rate limiting so active video and input remain tear-free and responsive.

## 5. Desktop Backend Event Names (UI Contract)

| Event | Direction | Payload |
|---|---|---|
| `transport:handoff` | Rust → UI | `{ serial, transport: "usb" \| "lan", handoff, rttMs? }` |
| `clipboard:remote` | Rust → UI | `{ text }` |
| `notification:received` | Rust → UI | `{ id, appName, title, body, timestamp, supportsQuickReply }` |
| `pair_lan_device` | UI → Rust | `{ host, port, label? }` |
| `sync_clipboard` | UI → Rust | `{ text, sha256 }` |
| `send_notification_reply` | UI → Rust | `{ id, text }` |
