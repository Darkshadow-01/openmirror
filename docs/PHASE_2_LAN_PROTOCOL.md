# Phase 2 — Wireless LAN (QUIC) & Continuity Wire Specification

Status: **Phase 2a protocol layer + Phase 2e Android LAN runtime implemented; desktop
peer/runtime pending.** The append-only wire types, strict bounded codecs, Kotlin
mirror, and cross-language golden vectors in §3.1 exist in the tree today, and the
Android agent now runs a Phase 2e QUIC/mDNS server (see §3.2). The desktop QUIC peer,
seamless USB ↔ LAN handoff runtime, video/control-over-LAN streaming, and desktop
continuity commands/events are **not implemented yet** (desktop UI controls stay
gated behind `get_capabilities`).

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
| `4` | Clipboard | Bidirectional | Planned: UTF-8 text or PNG digest + payload + SHA-256 echo-loop guard; Phase 2a implements only the append-only desktop→device UTF-8 text variant |
| `5` | Notifications | Bidirectional | Notification payload (`appName`, `title`, `body`, `supportsQuickReply`) + reply frame |
| `6+` | File Transfer | Bidirectional | Chunked (`256 KiB` default), resumable, SHA-256 verified, background priority |

Phase 2e Android runtime status: stream `0` handshake/control (HELLO, capability
negotiation, heartbeat, handoff ack), `2` audio, `4` clipboard, `5` notifications/reply,
and `6` file transfer are wired in the Android agent. Stream `1` video stays on USB and
stream `3` input-control injection over LAN is not wired yet (desktop peer absent and
the device-side injector is USB-session-bound).

### 3.1 Phase 2a wire additions (protocol layer implemented)

The raw envelope frame type is a little-endian `u32`. Existing serialized bytes are
unchanged: `VideoFrame = 0x02` and `ControlEvent = 0x03` remain the first two
`FrameType` enum variants (bincode indices `0`/`1`). `SESSION_INFO = 0x05` is a raw
envelope type with a 1..=64 UTF-8 byte display name (non-blank, no ISO control).
New envelope frame types are append-only:

| Frame type | Constant | Payload fields (bincode-compatible, little-endian) |
|---|---|---|
| `0x05` | `SESSION_INFO_FRAME_TYPE` | display name (1..=64 UTF-8 bytes) |
| `0x06` | `FRAME_TYPE_AUDIO` | `seq: u64`, `timestamp_us: u64`, `sample_rate_hz: u32` (= 48000), `channels: u8` (1..=2), `opus: Vec<u8>` (1..=8192 bytes) |
| `0x07` | `FRAME_TYPE_NOTIFICATION` | `id: u64`, `app_name: str` (1..=128), `title: str` (0..=256), `body: str` (0..=4096), `timestamp_ms: u64`, `supports_quick_reply: bool`, `icon: Option<Vec<u8>>` (when present 1..=65536 bytes) |
| `0x08` | `FRAME_TYPE_NOTIFICATION_REPLY` | `notification_id: u64`, `text: str` (1..=4096 bytes) |
| `0x09` | `FRAME_TYPE_FILE_TRANSFER_HEADER` | `transfer_id: u64`, `file_name: str` (1..=255 bytes; not `.` or `..`, no controls/`/`/`\`), `total_size: u64`, `chunk_size: u32` (1..=262144), `resume_offset: u64` (≤ `total_size`), `sha256: [u8; 32]` |
| `0x0A` | `FRAME_TYPE_FILE_CHUNK` | `transfer_id: u64`, `offset: u64`, `data: Vec<u8>` (1..=262144 bytes; `offset + len` must not overflow `u64`) |
| `0x0B` | `FRAME_TYPE_FILE_RESUME` | `transfer_id: u64`, `next_offset: u64` |
| `0x0C` | `FRAME_TYPE_FILE_HASH` | `transfer_id: u64`, `offset: u64`, `sha256: [u8; 32]` |
| `0x0D` | `FRAME_TYPE_CAPABILITY_NEGOTIATION` | `protocol_version: u16` (1..=2), `capabilities: u32` (known bits only), `display_name: str` (1..=64 bytes, non-blank, no controls) |
| `0x0E` | `FRAME_TYPE_HEARTBEAT` | `seq: u64`, `timestamp_us: u64`, `reply_to: Option<u64>` |
| `0x0F` | `FRAME_TYPE_ABR_FEEDBACK` | `seq: u64`, `rtt_us: u32` (≤ 60_000_000), `decode_p50_us: u32` (≤ 60_000_000), `target_bitrate_kbps: u32` (1000..=25000) |

Known capability bits: `VIDEO = 1 << 0`, `AUDIO = 1 << 1`, `CONTROL = 1 << 2`,
`CLIPBOARD = 1 << 3`, `NOTIFICATIONS = 1 << 4`, `FILE_TRANSFER = 1 << 5`.
Negotiation intersects the two peers' capability masks with the known mask after
validating both messages.

`ControlEvent` bincode variants remain append-only: `0 = Touch`, `1 = Key`,
`2 = Scroll`, `3 = Rotate`, `4 = Rekey`, `5 = Clipboard`. Clipboard payloads are a
length-prefixed strict UTF-8 string of 1..=262144 bytes (inclusive; invalid UTF-8,
empty, oversized, truncated, and trailing-byte inputs fail closed). The Android
server dispatch arm for variant 5 sits inside the `controlAuthorized` trust gate
and parses fail-closed without logging content.

**Validation rules (Rust + Kotlin mirror):** length prefixes are `u64` and
variable-length data uses bincode layout; every decoder checks each length against
its field cap and remaining input before allocation, rejects truncation, trailing
bytes, invalid UTF-8, invalid bool/Option tags, and out-of-range values. Rust also
preflights the existing `FrameDecoder` bincode layout before deserialization so a
hostile clipboard length cannot force a serde allocation. Caps and validation are
identical in both languages and pinned by `crates/core/tests/android_wire_contract.rs`.
Canonical payloads are emitted from the real Rust writers into
`crates/core/tests/crypto-vectors.json` and asserted byte-exact by Rust and Kotlin
tests.

**Not in Phase 2a:** QUIC stream framing/transport, mDNS, handoff runtime,
desktop `send_clipboard` UI command/runtime transport, and runtime dispatch for
audio/notification/file-transfer/capability/heartbeat/ABR. Phase 2e below implements
the Android half.

### 3.2 Phase 2e Android LAN runtime (Android-only; Rust/desktop contract pending)

The Android agent (`android-server/server-apk`) adds the Phase 2e LAN runtime on
`tech.kwik:kwik:0.10.3` (pure-Java QUIC, Java 11 bytecode; API 26+ gate because kwik
uses `java.time`) with `org.bouncycastle:bcpkix-jdk18on:1.78.1` for the in-memory
self-signed EC P-256 certificate kwik requires. Server ALPN is `openmirror/2`.

- **Framing:** every peer-initiated bidirectional QUIC stream starts with one channel
  byte (`0` handshake, `1` video, `2` audio, `3` control, `4` clipboard,
  `5` notifications, `6` file transfer — the Rust `STREAM_ID_*` values). The stream then
  carries `[4B little-endian length][envelope]` frames (max 4 MiB). Encrypted envelopes
  reuse the USB layout `[4B frame_type][4B epoch][8B seq][4B stream_id][4B ct_len][ct][16B tag]`,
  parsed by the same `parseControlWire`, with `stream_id = channel`.
- **Payload crypto:** payloads stay AEAD-encrypted even inside QUIC TLS. Keys are the
  existing X25519/HKDF-SHA256 `s2d`/`d2s` session keys; nonces reuse
  `buildWireNonce(epoch, seq, channel)`; AAD is the Android-local constant
  `openmirror-lan-v1:<channel>`. **Pending Rust pin:** the desktop QUIC peer must adopt
  the same AAD constant before cross-language interop is claimed.
- **Handshake/trust:** raw 32-byte X25519 public keys are exchanged on stream `0`
  (little-endian length-prefixed, like other LAN frames), the 6-word SAS is derived with
  the shared USB `computeSasFingerprint`, and `DesktopTrust` TOFU gating applies. Until
  the peer key is pinned/trusted, every non-handshake channel is refused. Capability
  negotiation (`0x0D`) validates both sides and intersects masks fail-closed; the
  Android mask gates `audio` on API 29+.
- **mDNS:** `NsdManager` advertises `_openmirror._tcp.` on port `7200` with TXT keys
  `v=2`, `plat=android`, `fp`, `caps` (`video,audio,control,clip,notif,file`).
  `fp` is a stable placeholder: a random 32-byte seed stored in app-private
  SharedPreferences, truncated to a 16-hex SHA-256 fingerprint. **Pending:** replace it
  with the device's X25519 identity-key fingerprint once identity-key storage lands; it
  is a discovery hint only and never authenticates.
- **Audio (stream `2`):** API 29+ `AudioPlaybackCapture` → platform `audio/opus`
  MediaCodec encoder, 48 kHz mono, 20 ms/960-sample frames, sealed as `FRAME_TYPE_AUDIO`
  (`0x06`). Requires `RECORD_AUDIO` (requested in `PermissionActivity`; denial leaves
  mirroring running with audio off).
- **Notifications + quick reply (stream `5`):** `NotificationListenerService`
  mirrors posted notifications (volatile in-memory pending map; user must grant
  notification access). Desktop quick replies (`0x08`) are injected through the
  original notification's `RemoteInput` action. Sending is gated on a trusted/authorized
  session.
- **Clipboard (stream `4`):** UTF-8 text via `ControlEvent::Clipboard` variant 5;
  `ClipboardEchoGuard` records only `SHA-256(utf8(text))` in RAM and drops echoes in both
  directions (never persisted).
- **File transfer (stream `6`):** outgoing header/chunk/hash via `FileTransferSender`;
  incoming transfers resume from the on-disk prefix, verify chunk offsets/ids and the
  final whole-file SHA-256, and write to app-private `files/incoming/` using the strict
  file-name validation (`0x09`..`0x0C`).
- **Handoff ack + state machine:** `Handoff.kt` implements the documented transport
  state machine (session id preserved) and a local handoff ack frame type `0x10`
  (`[1B version=1][1B transport 0=USB/1=LAN][1B accepted][8B LE session_id]`, 11 bytes)
  carried on stream `0`. **Pending Rust pin:** `0x10` is the next append-only frame type
  and does not exist in `crates/core` yet; the runtime does not pause/resume USB or
  switch transports automatically — the ack codec/state machine and send/receive hooks
  are in place only.

**Verification:** pure-JVM JUnit tests cover framing, AEAD round trip/tampering,
discovery TXT contract, capability negotiation, clipboard echo guard, resumable
file transfer, handoff codec/state machine, and shared HKDF/SAS vectors; Gradle
`:server-apk:testDebugUnitTest` and `:server-apk:assembleDebug` pass. **Not verified on
hardware or against a desktop peer** (desktop Rust has no QUIC/mDNS peer yet): kwik
on Android/TLS ECDHE behavior, NsdManager registration, AudioPlaybackCapture/Opus
encoder availability, NotificationListener quick reply, and real LAN transfer remain
device-run items.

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
