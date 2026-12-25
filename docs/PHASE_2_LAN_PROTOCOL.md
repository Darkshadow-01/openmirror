# Phase 2 — Wireless LAN (QUIC) & Continuity Wire Specification

> The normative wire contract is published in [PROTOCOL_V0.md](PROTOCOL_V0.md)
> (capabilities generated from `protocol/v0/capabilities.json`); this document
> tracks Phase 2 implementation status and pending work.

Status: **Phase 2a protocol layer, Phase 2b core QUIC transport, Phase 2c mDNS
discovery/pairing/persistence, Phase 2d desktop continuity runtime (#66), Phase 2e
Android LAN runtime, Phase 2f desktop clipboard/notifications/file-transfer wiring
(#68), Phase 2g integration/fault-injection/system tests + hardware smoke checklist
(#69), Phase 3 desktop audio playback + closed-loop ABR (#70), Android LAN video
sending (#80), desktop LAN video receive/render (#81), the Android LAN ABR
actuator (#84), selectable H.264/H.265 quality capabilities (#100), dynamic
orientation/rotation end-to-end over USB and LAN (#95), live automatic
USB↔LAN handoff (#85), and desktop per-device video quality/codec controls
(#101) implemented.** The
append-only wire types, strict bounded codecs, Kotlin mirror, and cross-language
golden vectors in §3.1 exist in the tree today.
`crates/core/src/transport/quic` implements the desktop `quinn` peer (§3.3) against the
same wire contract as the Android Phase 2e QUIC/mDNS server (§3.2),
`crates/core/src/discovery` implements the mDNS contract, TOFU/SAS pairing, and saved
LAN endpoints (§1.1) with desktop Tauri commands, and `crates/core/src/transport/handoff`
plus `crates/desktop/src/commands/continuity/` wire the USB ↔ LAN handoff state
machine and desktop LAN session runtime (`pair_lan_device`, `sync_clipboard`,
`send_notification_reply`, `send_file`, `cancel_file_transfer`, and the input
commands; `transport:handoff`, `clipboard:remote`, `notification:received`,
`transfer:update`). Phase 3 (#70) adds the
tested Opus decoder/jitter/ABR core (`crates/core/src/audio`), cpal playback via
PipeWire/ALSA/WASAPI/CoreAudio (`crates/desktop/src/audio.rs`), stream-0 heartbeats
with RTT measurement, and `AbrFeedback` emission respecting the persisted 1–25 Mbps
ceiling. `get_capabilities` turns on `lan`, `audio`, `video` (ffmpeg builds only),
`clipboard_sync`, `notifications`, `file_transfer`, `control`, and `rotate`;
`ios_control` stays off. The Android LAN video sender (#80) streams over encrypted QUIC stream
`1`, desktop LAN video receive/render (#81) validates and feeds those frames
through the existing decoder/Canvas2D-or-native renderer only while the video
sink and negotiated `CAPABILITY_VIDEO` are present, Android LAN control
receive/dispatch (#82) accepts authorized control events behind TOFU/SAS,
capability negotiation, epoch-0, and replay gates, and desktop LAN input send
(#83) routes touch/key/scroll/raw keycodes over authorized channel `3`, and
dynamic orientation/rotation (#95) sends validated absolute quarter-turns over
the active USB/LAN control path; Android applies them and resizes capture/encoders
when display dimensions change.
Trusted device controls (#102) extend the same append-only control path with
`DeviceControl` variant `8` and desktop/CLI send commands; hardware
cross-language verification remains pending.
QR-code LAN pairing (PRD F3.8) is implemented in core, desktop commands and the
Android LAN service: the desktop generates a strict bounded `openmirror://pair?...`
URI with its X25519 identity, target endpoint, single-use 128-bit secret and
expiry; the device proves possession with a stream-0 HMAC-SHA256 proof bound to
both identities, and both sides pin on success with TTL/failed-attempt exit and
pairing-frame gating outside pairing mode. SAS/TOFU remains unchanged as fallback.
The wire contract and golden vectors live in
[PROTOCOL_V0.md §2.3](PROTOCOL_V0.md) and `crates/core/tests/crypto-vectors.json`.

## 1. mDNS Discovery (`_openmirror._tcp.local`)

- **Default LAN port**: `7200` (configurable per saved endpoint)
- **TXT records**:
  - `v`: protocol version (`2`)
  - `plat`: `android` | `ios`
  - `fp`: truncated SHA-256 hex fingerprint of the device's X25519 identity key
  - `caps`: comma-separated capabilities (`video`, `audio`, `control`, `clip`, `notif`, `file`)
- **Trust rule**: TOFU on first pairing with 6-word/6-digit SAS verification. Reconnects verify the peer's public key silently against the OS keychain (`KWallet` / `Secret Service` / `Credential Manager` / `Keychain`).

### 1.1 Phase 2c desktop discovery, pairing & saved endpoints (#65)

`crates/core/src/discovery` implements the contract above for the desktop; the
transport/runtime composition is the handoff ticket (#66).

- **TXT contract:** `LanAdvertisement::parse_txt` accepts `v` in `1..=2`, `plat` =
  `android`/`ios`, `fp` = 16 lowercase hex chars (uppercase is normalized), and `caps`
  names `video`/`audio`/`control`/`clip`/`notif`/`file` mapped to the Phase 2a mask.
  Unknown keys are ignored for forward compatibility; missing/duplicate known keys,
  unknown platforms/capabilities, and out-of-range versions fail closed.
  `encode_txt` emits the same four records and validates the advertisement first.
- **Bounds (before allocation):** ≤ 16 TXT records, keys ≤ 32 bytes, values ≤ 256
  bytes, labels ≤ 64 bytes, hosts ≤ 255 bytes, port 1..=65535, capability mask ⊆ known
  bits. `browser::endpoint_from_service` re-validates the assembled `LanEndpoint`;
  foreign service types are rejected (`_openmirror._tcp.` from Android and
  `_openmirror._tcp.local.` from mdns-sd are the same service).
- **Discovery:** `browser::discover_lan_devices` browses `_openmirror._tcp.local.` with
  `mdns-sd 0.11.5` for a bounded timeout, caps results at 32, and returns one validated
  endpoint per fingerprint. `fp` is a discovery hint only; it never authenticates.
- **Pairing/trust:** `pairing::PairingSession` derives the shared USB combined
  fingerprint/SAS from the X25519 keys and applies the TOFU rules: accept pins the peer
  key on first pairing, reject pins nothing, a reconnect with the same key is silent,
  and a key that differs from an existing pin is a hard `PeerKeyMismatch` (never
  overwrite). Pins live in the OS keychain (`KeychainPeerPins`, service `openmirror`,
  `lan-peer-<fp>`); `expected_peer()` returns the pinned key for
  `QuicClientConfig::expected_peer`. The QUIC handshake already enforces the same rules
  (`verify_peer_identity`/`confirm_sas`); #66 composes them.
- **QR pairing (#90):** `discovery::qr_pairing` provides strict `openmirror://pair?...`
  URI parsing/encoding, HMAC-SHA256 proof generation/verification (domain
  `openmirror-qr-pair-v1`, desktop+device public keys+expiry) and `QrPairingMode`
  with single-use consumption, expiry and a 5-failed-attempt limit. `QuicConfig.pairing`
  enables the stream-0 `0x11` proof / `0x12` ack exchange on the handshake; successful
  pairing marks both transports trusted without SAS and pins the peer keys, while
  non-pairing connections follow the untouched SAS/TOFU handshake. Desktop commands
  `create_lan_pairing_qr` and `pair_lan_device_qr` are registered in `lib.rs`/bindings;
  Android `QuicLanServer.startQrPairing` consumes a scanned/pasted URI from the service
  intent and mirrors the same proof/ack validation (Kotlin `QrPairing.kt` and
  `QrPairingTest.kt` share the Rust golden vectors). Live QR scanning/paste UI and a
  persistent Android X25519 identity remain pending.
- **Persistence:** SQLite `lan_endpoints` stores `fingerprint_hex`, `label`, `platform`,
  `capabilities`, `host`, `port`, `last_seen_at` only — no keys, secrets, or tokens.
  Writes validate and fail closed; corrupt rows are skipped on list and error on get.
  #91 adds `paired_devices` (nickname, platform, `last_seen_at`, connection
  preferences — metadata only) and `session_history` (`device_id`, `transport`,
  timestamps, disconnect reason); #101 replaces the old resolution preset with
  validated protocol video prefs (`preferred_codec`, `preferred_max_size`,
  `preferred_max_fps`, `preferred_bitrate_kbps`) — still metadata only, with no
  reported capability snapshots or keys — and migrates legacy `preferred_resolution`
  rows. Peer keys remain keychain-only, and forgetting a device unpins its keychain
  entry before deleting the row so the next connection must verify SAS again.
- **Desktop commands:** `discover_lan_devices` (timeout clamped to 500..=10000 ms),
  `list_saved_lan_endpoints`, `save_lan_endpoint`, `delete_saved_lan_endpoint`.
- **Phase 2d desktop runtime (#66):** `commands::continuity` owns one active
  `QuicTransport` in a single task (`select!` over incoming frames and Tauri commands)
  and a `ContinuityState` holding the `HandoffMachine`, active pairing, and RAM-only
  echo hashes. `pair_lan_device` loads the desktop identity (`IdentityStore`), resolves
  an optional saved endpoint pin and passes it as `expected_peer`, connects, derives the
  real discovery fingerprint (`discovery_fingerprint(peer_key)`), checks the keychain
  pin (`KeychainPeerPins`), and returns `{ fingerprint, label, sas, trusted }`. A first
  pairing stays locked (all data channels closed) until `verify_fingerprint` confirms
  the SAS and pins the peer key; `reject_fingerprint` stops the LAN leg and pins
  nothing. `sync_clipboard` validates text and confirms the supplied SHA-256 matches;
  `send_notification_reply` validates a `QuickReply`. `get_capabilities` reports
  `lan: true`; other continuity flags remain false until #68.
- **Verification:** Rust tests cover TXT parse/encode bounds, endpoint validation,
  SQLite round trip/upsert/corruption, no-key-column schema, pairing trust rules
  (accept/reject/reconnect/mismatch), and a mocked-records → persistence → pairing
  integration over a loopback endpoint. A real multicast browse was not verifiable on
  the build host (mdns-sd selected a point-to-point VPN interface), so live discovery
  remains a host/device item.
- **Android parity:** TXT keys/values, caps names, 16-hex `fp`, and the version range
  match `LanDiscovery.kt`; Android's `fp` is still a random-seed placeholder (documented
  in §3.2), which desktop treats as a hint only.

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
- **Implementation (`crates/core/src/transport/handoff.rs`):** `HandoffState`
  (`idle`, `usb_active`, `lan_fallback`, `promoting_usb`) and `HandoffMachine` encode
  the transitions: `usb_connected` (`idle → usb_active` or `lan_fallback →
  promoting_usb`), `usb_lost(lan_reachable)` (`usb_active`/`promoting_usb` →
  `lan_fallback` when LAN is reachable else `idle`), `promoted(trusted)` (`promoting_usb`
  → `usb_active` if trusted else `lan_fallback`, never dropping the mirror),
  `lan_established` (`idle → lan_fallback`; standby no-op while USB is active),
  `lan_lost` (`lan_fallback → idle`), and `apply_ack(&HandoffAck)` (session id must
  match the active session; only a matching `Usb` ack while `promoting_usb` applies).
  Each transition that opens a new leg increments `key_epoch` and sets `rekey: true`;
  the session id fixed at construction never changes. A first pairing connects with no
  `expected_peer` and stays SAS-locked until `verify_fingerprint` confirms it; trusted
  reconnects pass the pinned key via `expected_peer`. Desktop commands emit
  `transport:handoff` for USB start/stop and LAN establishment/loss; incoming
  `HandoffAck` frames drive the same event. Clipboard/notification payloads are
  volatile in RAM only (no SQLite writes) and clipboard echoes matching the
  last-sent SHA-256 are dropped.

  **Live session wiring (#85):** `start_raw_session` calls `usb_promoting`
  before probing USB while a LAN leg is active and emits `usb_active` only
  after the first frame; timeout, connect, resolution, or first-frame failure
  calls `usb_promotion_failed` and returns to the still-live LAN leg (or emits
  `idle` + `session:ended` if LAN also dropped). The USB reader task clears the
  control sender on USB loss and either falls back to the live LAN leg or
  reconnects the newest saved trusted pinned endpoint with a bounded connect
  timeout; no reachable LAN leg emits `idle` + `session:ended`. Every
  transition emits a structured `session handoff audit` tracing line
  (`session_id`, `key_epoch`, `rekey`, `serial`, `transport`, `handoff`). The
  frontend listener updates the active session transport from
  `transport:handoff` (and marks it disconnected on `idle`), and a fresh USB
  sighting during a LAN session attempts promotion via `forward_port` +
  `start_raw_session`. This tree has no persisted session-history table; the
  audit record is the structured tracing line.

## 3. Dedicated QUIC Streams (Zero Head-of-Line Blocking)

| Stream ID | Type | Direction | Payload |
|---|---|---|---|
| `0` | Handshake & Control | Bidirectional | X25519 KEX, `SESSION_INFO`, ABR hints, handoff ack, video capabilities/settings (`0x13`/`0x14`) |
| `1` | Video | Device → Desktop | H.264 / H.265 NAL units, CBR, 0 B-frames, adaptive 1–25 Mbps |
| `2` | Audio | Device → Desktop | Opus 48 kHz, 20 ms frames, 20 ms jitter buffer |
| `3` | Input Control | Desktop → Device | Touch/key/keycode/scroll/text/multi-touch/device control/nav (blocked until SAS verified) |
| `4` | Clipboard | Bidirectional | Planned: UTF-8 text or PNG digest + payload + SHA-256 echo-loop guard; Phase 2a implements only the append-only desktop→device UTF-8 text variant |
| `5` | Notifications | Bidirectional | Notification payload (`appName`, `title`, `body`, `supportsQuickReply`) + reply frame |
| `6+` | File Transfer | Bidirectional | Chunked (`256 KiB` default), resumable, SHA-256 verified, background priority |

Phase 2e Android runtime status: stream `0` handshake/control (capability
negotiation, video capability/settings frames, heartbeat, handoff ack), `1` video, `2` audio, `3` input control
(authorized `Touch`/`Key`/`Scroll`/`Text`/`MultiTouch` (variant 7)/`DeviceControl` (variant 8) events forwarded to
the shell-UID injector; see §3.2), `4` clipboard, `5` notifications/reply, and `6` file transfer are
wired in the Android agent. Stream `1` video is gated on TOFU authorization,
negotiated `CAPABILITY_VIDEO`, and an attached stream `1`; the desktop runtime
(#81) decodes, bounds-checks and feeds authorized stream-1 frames into
`Renderer::feed_nal` through a video-sink seam. Stream `3` control is gated on
TOFU authorization, negotiated `CAPABILITY_CONTROL`, epoch 0, and replay
protection; desktop LAN input send routes touch/key/scroll/raw keycodes over
authorized channel `3` (loopback-tested, hardware verification pending). The
Phase 2d desktop runtime (#66) negotiates clipboard +
notification capabilities, processes incoming clipboard/notification/handoff-ack
frames, and emits the `clipboard:remote`, `notification:received`, and
`transport:handoff` events. Phase 3 (#70) adds desktop stream-2 audio: encrypted
`AudioFrame` payloads are validated, buffered (20 ms jitter buffer), Opus-decoded, and
played through cpal when `audio_forwarding` is enabled. The runtime sends stream-0
heartbeats (`FRAME_TYPE_HEARTBEAT`) to measure RTT and emits `FRAME_TYPE_ABR_FEEDBACK`
every 5 decoded/played 20 ms frames or when queue congestion is detected; the target is
clamped to 1–25 Mbps and the persisted `max_bitrate_kbps` ceiling. Android
`QuicLanServer` consumes `FRAME_TYPE_ABR_FEEDBACK`, validates it and applies the
desktop-computed target clamped to 1–25 Mbps and the persisted ceiling to the
dedicated LAN `H264Encoder` (`PARAMETER_KEY_VIDEO_BITRATE`), reset on session
authorization and on ceiling changes; replay/out-of-range feedback fails closed.
The USB `H264Encoder` is a separate instance and is never wired to LAN ABR, so
LAN feedback cannot throttle USB streaming. The desktop (`AudioSession`/Rust
`AbrController`) owns the rate policy. Live on-device verification remains pending.
Desktop LAN video receive/render (#81) landed: stream-1 frames pass strict
`QuicVideoFrame` bounds/layout validation matching Android `LanVideo.kt` before
render, `DESKTOP_LAN_CAPABILITIES` includes `CAPABILITY_VIDEO` on ffmpeg builds
only, and the runtime advertises it only once a video sink is attached (the
Tauri-managed `Renderer` on ffmpeg builds); tampered/replayed/oversized/
unauthenticated frames fail closed in `crates/core/src/transport/quic` before
reaching the runtime. `Renderer::feed_nal` keeps the software decoder and
existing `frame://` Canvas2D fallback pipeline. LAN input control (#83) routes desktop
input over authorized channel `3`; hardware verification and the remaining UI
flows remain pending; desktop file-transfer dispatch landed in #68.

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
| `0x10` | `FRAME_TYPE_HANDOFF_ACK` | `[1B version=1][1B transport 0=USB/1=LAN][1B accepted 0/1][8B LE session_id]` (11 bytes; `session_id` non-negative) |
| `0x13` | `FRAME_TYPE_VIDEO_CAPABILITIES` | `VideoCapabilities { codecs: Vec<VideoCodecSupport> }` (0..=2 unique codecs); each support `{ codec: u8 (0=H.264, 1=H.265), max_width: u32 (1..=8192), max_height: u32 (1..=8192), max_fps: u16 (1..=120), min_bitrate_kbps: u32 (1000..=25000), max_bitrate_kbps: u32 (1000..=25000, ≥ min) }`. Device → desktop on stream `0` after capability negotiation/QR ack, authorization, and only when `CAPABILITY_VIDEO` negotiated (resent on first-pairing trust); H.265 only when hardware-supported |
| `0x14` | `FRAME_TYPE_VIDEO_SETTINGS` | `VideoSettings { codec: u8 (0=H.264, 1=H.265), max_size: u32 (0 = native, or 64..=8192 long-edge cap), max_fps: u16 (1..=120), bitrate_kbps: u32 (1000..=25000) }`. Desktop → device on stream `0` only when authorized and `CAPABILITY_VIDEO` negotiated; malformed/out-of-range/unsupported settings fail closed |

Known capability bits: `VIDEO = 1 << 0`, `AUDIO = 1 << 1`, `CONTROL = 1 << 2`,
`CLIPBOARD = 1 << 3`, `NOTIFICATIONS = 1 << 4`, `FILE_TRANSFER = 1 << 5`.
Negotiation intersects the two peers' capability masks with the known mask after
validating both messages.

`ControlEvent` bincode variants remain append-only: `0 = Touch`, `1 = Key`,
`2 = Scroll`, `3 = Rotate`, `4 = Rekey`, `5 = Clipboard`, `6 = Text`, `7 = MultiTouch`,
`8 = DeviceControl`, `9 = InputMode`, `10 = RelativeMouse`. Clipboard payloads are a length-prefixed strict UTF-8 string of
1..=262144 bytes (inclusive; invalid UTF-8, empty, oversized, truncated, and
trailing-byte inputs fail closed). Text input payloads are the same layout capped
at 1..=4096 UTF-8 bytes (`TEXT_INPUT_MAX_BYTES`); both parse fail-closed without
logging content. MultiTouch (`#96`, variant 7) carries `1..=10` unique pointer
samples (each `pointer_id` in `0..=31`, `action` 0..=3, finite non-negative
`x`/`y`, finite `pressure` in `0..=1`) plus `timestamp_us`; its count is bounded
before allocation and the exact `20 + 20 × N` byte length is required.
DeviceControl (`#102`, variant 8) is a kind-only 16-byte payload: `action: u8`
(0=screen_off, 1=stay_awake_on, 2=stay_awake_off, 3=power, 4=volume_up,
5=volume_down) plus `timestamp_us: u64`; actions outside `0..=5`, wrong lengths,
or trailing bytes fail closed and no action content is logged. InputMode
(`#104`, variant 9) is a 16-byte payload (`mode` 0=injected, 1=optional physical
UHID via the helper, plus `timestamp_us`); RelativeMouse (variant 10) is a
17-byte payload (`dx`/`dy` i16 LE, 8-bit button bitmap, `timestamp_us`). Both
are validated behind the same trust/capability/epoch gates; relative mouse is
dropped unless UHID mode is active. Key `modifiers`
carry Android `KeyEvent` meta-state bits (mask `0x7770FF`); character/text Down
events inject Unicode via `ACTION_MULTIPLE`/`KEYCODE_UNKNOWN` and repeat counts
are derived from consecutive same-keycode Down events. The Android server
dispatch arms for variants 5, 6 (Text), 7 (MultiTouch), 8 (DeviceControl),
9 (InputMode), and 10 (RelativeMouse)
sit inside the `controlAuthorized` trust gate; variant 7 drives multi-pointer
MotionEvents (single-touch variant 0 is unchanged).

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
audio/notification/file-transfer/capability/heartbeat/ABR. Phase 2e/2b below implement
the transport halves.

### 3.2 Phase 2e Android LAN runtime (Android; wire contract pinned by Rust)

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
  `buildWireNonce(epoch, seq, channel)`; AAD is `openmirror-lan-v1:<channel>`, pinned by
  Rust `transport::quic::framing::lan_aad` so both peers interoperate.
- **Handshake/trust:** raw 32-byte X25519 public keys are exchanged on stream `0`
  (little-endian length-prefixed, like other LAN frames), the SAS is derived with
  the shared USB fingerprint over both keys, and `DesktopTrust` TOFU gating applies.
  Until the peer key is pinned/trusted, every non-handshake channel is refused.
  Capability negotiation (`0x0D`) validates both sides and intersects masks fail-closed;
  the Android mask gates `audio` on API 29+ and omits `video` when no encoder probe
  succeeds. Computed keys and the first 6 fingerprint bytes match the Rust peer;
  Android renders the fingerprint as 12 hex digits while the Rust desktop renders the
  same bytes as 6 words. After QR proof/ack (or immediately without QR), the device
  reports `VideoCapabilities` (`0x13`) on stream `0` only when `CAPABILITY_VIDEO`
  was negotiated and the session is authorized; first-pairing sessions resend the
  report after trust confirmation. Desktop `VideoSettings` (`0x14`) is accepted only
  from an authorized session with negotiated `CAPABILITY_VIDEO`.
- **USB video settings parity (#101):** `SocketServer` sends sealed
  `VideoCapabilities` and 16-hex `DeviceIdentity` frames after the USB handshake
  (bincode `FrameType` declaration indices `13`/`14`, `FramePayload` variants
  `4`/`5`, stream `0`, AAD `openmirror-caps`; empty capabilities are not sent).
  It accepts `0x14` `VideoSettings` on the encrypted USB control envelope only
  when `controlAuthorized` (TOFU-authorized desktop), after replay/AEAD
  validation, payload decode, and `videoCapabilitiesSupportSettings` against the
  advertised capabilities; `MirrorService` applies accepted USB settings to the
  USB encoder only, while LAN settings apply only to the dedicated LAN encoder
  (separate from the USB encoder/ABR). Malformed, unauthorized, or unsupported
  settings fail closed without changing the running encoder. Known
  limits: `DeviceIdentity` remains the stable random per-install discovery seed
  (`DeviceIdentity.kt`), not the X25519 identity-key fingerprint; the #101
  Kotlin test/build and on-device behavior were not run on the build host.
- **mDNS:** `NsdManager` advertises `_openmirror._tcp.` on port `7200` with TXT keys
  `v=2`, `plat=android`, `fp`, `caps` (`video,audio,control,clip,notif,file`).
  `fp` is a stable placeholder: a random 32-byte seed stored in app-private
  SharedPreferences, truncated to a 16-hex SHA-256 fingerprint. **Pending:** replace it
  with the device's X25519 identity-key fingerprint once identity-key storage lands; it
  is a discovery hint only and never authenticates.
- **Video (stream `1`, #80/#84/#100):** separate USB and LAN `H264Encoder`
  instances are fed from two virtual displays and share the probed encoder
  profiles. `VideoEncoderProbe` scans surface-input encoders: H.265 is reported
  only for hardware encoders, H.264 prefers a hardware encoder and keeps a
  software H.264 fallback. `VideoEncoding` clamps ranges to the wire bounds,
  plans startup/config settings, scales resolution to `max_size` (long edge)
  within probed max dimensions/alignment, and rejects unsupported
  codec/FPS/bitrate settings fail-closed. If hardware H.265 fails to start,
  the encoder falls back to H.264 with FPS/bitrate clamped to the H.264 profile
  and every emitted frame carries the actual encoding codec. The USB encoder
  sends only to `SocketServer.sendFrame(..., codec)`; the LAN encoder offers
  frames to `QuicLanServer` non-blockingly and is the sole actuator target for
  LAN ABR feedback (1–25 Mbps clamped to the persisted ceiling, reset on
  authorization). A bounded `LanVideoPump` queue (drop-newest; no blocking of
  the encoder thread) writes bincode `QuicVideoFrame` payloads (`seq`,
  `timestamp_us`, actual `codec` 0/1, `is_keyframe`, `width`, `height`, `data`
  1..=4,194,230 bytes) through the encrypted stream-1 envelope (`0x02`, max
  4 MiB frame). Sending requires authorization, negotiated `CAPABILITY_VIDEO`,
  and an attached stream `1`. Keyframes prepend codec config (SPS/PPS for
  H.264, VPS/SPS/PPS for H.265 when exposed). Bitrate settings/ABR apply live
  via `MediaCodec.PARAMETER_KEY_VIDEO_BITRATE` (a rejected live update fails
  the settings apply instead of reporting success); codec/resolution/FPS
  changes restart the `MediaCodec` and resize/reattach the `VirtualDisplay`
  surface (Android exposes no standard live FPS parameter). USB behavior
  remains isolated from LAN ABR.
- **Audio (stream `2`):** API 29+ `AudioPlaybackCapture` → platform `audio/opus`
  MediaCodec encoder, 48 kHz mono, 20 ms/960-sample frames, sealed as `FRAME_TYPE_AUDIO`
  (`0x06`). Requires `RECORD_AUDIO` (requested in `PermissionActivity`; denial leaves
  mirroring running with audio off).
- **Input control (stream `3`):** authorized sessions with negotiated
  `CAPABILITY_CONTROL` decrypt epoch-0 `ControlEvent` frames (`0x03`) and dispatch
  bounded variants `0` Touch, `1` Key (including raw keycodes, character, and
  meta-state modifiers), `2` Scroll, `6` Text (1..=4096 UTF-8 bytes), `7`
  MultiTouch (1..=10 unique pointer samples), `8` DeviceControl (screen off,
  stay awake on/off, power, volume up/down), `9` InputMode (injected vs optional
  physical UHID), and `10` RelativeMouse to the existing shell-UID injector
  through `InjectorBridge` (same helper/token as USB).
  Pre-trust, unnegotiated, replayed, malformed, truncated/trailing, out-of-range,
  and non-injection variants (`3`/`4`/`5`) fail closed; variant `7` drives
  multi-pointer MotionEvents while single-touch variant `0` and USB dispatch
  behavior are unchanged. Unsupported OEM/API device-control behavior is logged
  and no-ops inside the helper (no error frame is returned to the desktop).
  Desktop `send_touch`/`send_multi_touch`/`send_key`/`send_scroll`/`send_keycode`
  route to the active LAN session's channel `3` after SAS verification (shared
  coordinate/key mapping for every pointer, raw-keycode whitelist `{3, 4, 187}`,
  fail-closed without silent USB fallback). `send_device_control` uses the same
  SAS gate and control transport; the session menu exposes screen off, stay-awake
  toggle, power, and volume up/down and honest-disables them with a reason when
  `control` is off or the session is iOS view-only. Multi-touch (#97) sends
  bounded variant-7 pointer batches from touchscreen two-finger and trackpad
  pinch gestures and cancels all tracked pointers on lost/cancelled input.
  CLI v0 exposes `input device <action>` on its existing USB-only input path.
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
  state machine (session id preserved) and the handoff ack frame type `0x10`
  (`[1B version=1][1B transport 0=USB/1=LAN][1B accepted][8B LE session_id]`, 11 bytes)
  carried plaintext on stream `0`. Rust pins the same frame type and codec
  (`FRAME_TYPE_HANDOFF_ACK`, `HandoffAck`, stream-0 `send_handoff_ack`). The runtime
  does not pause/resume USB or switch transports automatically — the ack codec and
  state-machine hooks are in place only (handoff runtime is the follow-up ticket).
- **Handshake key persistence:** Android currently generates a fresh X25519 keypair per
  QUIC connection; identity-key storage is not wired yet. Desktop `DesktopTrust` pins
  therefore only hold for a stable peer identity and need Android identity-key
  persistence before silent LAN reconnects work end-to-end.

**Verification:** pure-JVM JUnit tests cover framing, AEAD round trip/tampering,
discovery TXT contract, capability negotiation, LAN video framing/bounds and
authorization/capability gating, video capability/settings wire vectors and
authorization/range rejection, encoder profile selection (hardware H.265 only,
hardware H.264 preferred/software fallback), resolution scaling, settings
planning and encoder pending/live apply bounds, clipboard echo guard, resumable
file transfer, handoff codec/state machine, LAN control dispatch
gates/bounds, and shared HKDF/SAS vectors; `VideoCapabilitiesWireTest` also
adds the #101 settings-vs-capability support case. Earlier #100 Gradle
`:server-apk:testDebugUnitTest` and `:server-apk:assembleDebug` passed; the
#101 Kotlin test/build was not run on the build host. **Not yet verified
on hardware or cross-language against the Rust peer** (both sides have unit/loopback
coverage against the same pinned contract): kwik on Android/TLS ECDHE behavior,
NsdManager registration, AudioPlaybackCapture/Opus encoder availability,
NotificationListener quick reply, LAN control injection through the shell helper,
LAN video capture-to-desktop decode, and real LAN transfer remain device-run items.

### 3.3 Phase 2b desktop core QUIC transport (`crates/core`)

`crates/core/src/transport/quic` implements the desktop LAN transport with
`quinn 0.11` + `rustls` (ring provider) and a second `Transport` implementation beside
USB. It follows the §3.2 contract; Phase 2a wire types and codecs are unchanged.

- **Handshake.** ALPN `openmirror/2`. The client opens stream `0`, writes channel byte
  `0`, and the peers exchange raw 32-byte X25519 public keys
  (`[4B LE len=32][pubkey]`). Session keys are the shared HKDF over
  `X25519(own private, peer public)` (`openmirror-v1-d2s-enc` / `-s2d-enc`); the client
  transmits with `d2s`, the device with `s2d`. Both sides then exchange the Phase 2a
  `CapabilityNegotiation` (`0x0D`) in plaintext stream-0 frames and intersect masks
  fail-closed. Every frame and length is bounded before allocation.
- **TOFU/SAS.** The 6-word SAS is the existing combined fingerprint over the exchanged
  public keys (same first 6 digest bytes Android displays as hex). A trusted reconnect
  passes `expected_peer` and fails closed on mismatch; a first pairing (`None`) leaves
  **all data channels locked** until `confirm_sas()` is called. Once trusted, the client
  opens one bidirectional QUIC stream per negotiated channel (preceded by its channel
  byte) so the device can send back; the server accepts and binds those streams.
- **Framing.** Data streams carry `[4B LE length][envelope]` frames (max 4 MiB):
  `[4B frame_type][4B epoch=0][8B seq][4B channel][4B ct_len][ct][16B tag]`. Payloads
  are AEAD-sealed with per-channel AAD `openmirror-lan-v1:<channel>`, nonce
  `Nonce::from_seq_and_stream(seq, channel)`, and a monotonic per-channel sequence
  starting at `0`; a shared `ReplayGuard` rejects duplicate or out-of-order sequences
  before decryption. A nonzero epoch, wrong channel, malformed envelope or auth failure
  fails closed. Data channels (`1..=6`) have no plaintext path.
- **Streams and priorities.** `3/0` control/input `0`, `1` video `1`, `2` audio `2`,
  `4/5` clipboard/notifications `4`, `6` file transfer `6`. Sending on a channel whose
  capability was not negotiated fails closed; file/audio/notification/clipboard payloads
  use the Phase 2a codecs and `ControlEvent::Clipboard`.
- **Stream-0 control.** Capability negotiation (`0x0D`), `Heartbeat` (`0x0E`),
  `AbrFeedback` (`0x0F`), `HandoffAck` (`0x10`), `VideoCapabilities` (`0x13`),
  and `VideoSettings` (`0x14`) travel as plaintext
  `[4B len][4B type][payload]` frames on stream `0` (the §3.2 Android contract);
  `send_bitrate_hint` clamps targets to the 1–25 Mbps range. The Rust transport
  exposes `send_video_capabilities`/`send_video_settings` helpers with strict
  payload validation. #101 wires these into the desktop runtime: stream-0
  `VideoCapabilities` (`0x13`) are decoded fail-closed; reports received before
  desktop SAS confirmation are held in the session task and committed only after
  unlock, then stored per paired-device fingerprint in `ContinuityState`, emitted
  as `session:video-capabilities`, and answered with persisted per-device
  `VideoSettings` clamped via `VideoCapabilities::clamp_settings`; live pref
  changes go through `send_lan_video_settings` and clamp/fail closed against the
  known capabilities. Unauthenticated, malformed, or unsupported
  capability/settings frames never mutate shared state or reach the UI. Stream 0
  carries only protocol control, never
  mirror/input/clipboard/notification/file payloads.
- **TLS role.** QUIC TLS uses an ephemeral self-signed certificate and accepts any
  server certificate because the certificate is not the identity; peer identity and
  end-to-end keys come from the app-layer X25519 handshake. Each transport transition
  opens a fresh QUIC connection with fresh TLS ephemeral keys; app-layer keys follow the
  §3.2 contract (one exchanged X25519 key per peer, so identity keys drive KDF).
  Known limit: a future dual-key/Noise-style handshake would add forward-secret
  app-layer keys; today that requires a protocol revision on both peers.

**Desktop runtime (#66/#68/#70):** `crates/desktop/src/commands/continuity/` composes
the QUIC client, discovery fingerprints, keychain pins, and the handoff state machine.
Incoming frames are dispatched to `clipboard:remote` / `notification:received` /
`transfer:update` (validated codecs, echo guard on clipboard), stream-0 `HandoffAck`
frames, and stream-2 audio frames. Outbound commands `pair_lan_device`, `sync_clipboard`,
`send_notification_reply`, `send_file` (base64 file + caller SHA-256 validated before
queueing; progress emitted per chunk), `cancel_file_transfer`,
`pause_file_transfer`, `resume_file_transfer`, `list_audio_output_devices`, and the
input commands `send_touch`/`send_key`/`send_scroll`/`send_keycode`/`send_device_control` are registered and
emitted in `bindings.ts`. With a LAN session installed, input commands send
bincode `ControlEvent` frames on channel `3` (`0x03`) only after SAS confirmation and
negotiated `CAPABILITY_CONTROL`; without one they keep the USB sender, and a failed
LAN send never falls back silently. `get_capabilities().control` reports this support
truthfully and the UI honest-disables nav/input/device controls when it is off (and
marks iOS sessions view-only). No session-pause runtime or `control_events` audit
table exists in this tree; if either returns, device controls must join pause gating
and kind-only audit logging. Incoming stream-6 headers start a
`FileTransferReceiver` in `~/Downloads/OpenMirror` (test override in `cfg(test)` only),
reply with `FileResume`, write to a `.part` file, verify whole-file SHA-256 and rename
only on match, and emit `transfer:update`
(`{ id, name, size, transferred, status, error, path }`, incoming ids `recv-<id>`).
Chunks are paced by `TransferRate` (default 16 Mbps, clamped 1..=25 Mbps).

**Per-device video quality controls (#101):** SQLite `paired_devices` stores
validated `preferred_codec` (`h264`/`h265`), `preferred_max_size` (0 native or
64..=8192 long-edge cap), `preferred_max_fps` (1..=120), and
`preferred_bitrate_kbps` (1,000..=25,000). `set_paired_device_prefs` validates
protocol ranges, fails closed against known `VideoCapabilities` (protocol-valid
prefs can still be saved when the device has not reported capabilities in this
run and are negotiated on connect), persists, and applies live to the active
matching USB or LAN leg. LAN clamps persisted prefs against stream-0
capabilities on connect and live changes; USB reads sealed capabilities/identity
and applies clamped persisted prefs over the `0x14` control envelope, while
Android applies only TOFU-authorized, validated settings to the USB encoder and
applies LAN settings only to the dedicated LAN encoder.
`get_device_video_capabilities` returns the last in-memory capability report
(never persisted); Settings → Devices provides the per-device "Edit video
settings" dialog (H.264/H.265 selector, max size/FPS/bitrate inputs, capability
fetch plus `session:video-capabilities` listener, unsupported codecs honestly
disabled with reasons, validation/backend errors shown), and the Settings global
default codec row was removed. CLI flags/commands for video settings are
deferred (`docs/CLI.md`) and hardware smoke rows remain pending.

**Resumable/queued transfers (#86):** `send_file` validates the name, base64 and
caller SHA-256, then queues the file in RAM and returns; queued files start
automatically when a LAN leg is ready (offline queue) or after the current transfer
finishes. Each outgoing transfer sends its header, waits for the peer's `FileResume`
(fail closed on mismatched ids/out-of-range offsets), and streams from the
acknowledged offset; the sender keeps the transfer offset on pause (`paused` event) or
LAN drop and requeues it with that offset, so a reconnect resumes through the same
`FileResume` handshake. Cancelled transfers drop their queued bytes and emit
`cancelled`; pause/resume/cancel are exposed to the UI tray. Incoming receivers keep
their `.part` file and receiver state across LAN reconnects: a resent header for the
same transfer id/file/size/digest replays `FileResume` at the on-disk offset, while a
reused id for a different file aborts and deletes the partial (fail closed).

**Phase 2f settings & UI (#68):** SQLite `app_settings` persists the allowlisted
booleans `auto_connect_lan`, `usb_fallback_to_lan`, `clipboard_sync`,
`clipboard_paused`, `notification_mirroring` and `drag_drop_transfer` with strict
validation and per-key fail-safe reads (missing/corrupt values fall back to defaults;
no clipboard/notification content is stored). Clipboard and notification history stays
volatile in RAM only. The desktop UI calls `sync_clipboard` after local SHA-256 dedupe,
sends only when clipboard sync is enabled and not paused, writes incoming remote text to
the OS clipboard only when browser permission allows (failure leaves the RAM entry
intact), requests explicit `Notification` permission for desktop alerts, calls
`send_notification_reply` for quick replies, and drives the TransferTray from
`send_file`/`cancel_file_transfer`/`transfer:update`.

**Phase 2g tests & hardware checklist (#69):** `crates/core/tests/fault_injection.rs`
adds a loopback QUIC fake-device harness over a lossy UDP relay (packet loss),
abrupt mid-mirror close/unplug, and hostile/oversized frame rejection.
`QuicTransport::recv` now also watches `conn.closed()` so peer unplug surfaces
immediately instead of waiting for the idle timeout. Desktop runtime loopback tests
cover duplicate clipboard/echo loops, bad file hash cleanup, oversized header/chunk
rejection, first-pairing channel lock for every data command, and USB unplug → LAN
fallback → idle. Playwright `tests/flows/real-backend.spec.ts` drives the real
backend (feature-gated `openmirror-test-bridge`: SQLite settings, loopback QUIC
device events, clipboard, quick reply, drag-drop file, unplug) and skips when the
bridge binary is not built locally; `.github/workflows/test.yml` `real-backend` builds
the bridge and sets `OPENMIRROR_REQUIRE_REAL_BACKEND=1` so CI fails if the bridge is
missing. Hardware-only checks are enumerated per OS/device in
`docs/PHASE_2_HARDWARE_SMOKE.md` and remain **pending hardware**.

**Phase 3 desktop audio runtime (#70):**
- **Playback (`crates/desktop/src/audio.rs`):** one dedicated worker thread owns cpal
  `Stream`/device objects; decoded stereo 48 kHz f32 PCM feeds a bounded 48,000-frame
  ring (oldest dropped under overload). Device names are validated; a failed selection
  logs and keeps the previous stream. **Known limit:** only 48 kHz output
  configurations are opened; non-48 kHz-only devices fail closed rather than resample
  (`shortcut:` documented in `open_stream`).
- **Core audio (`crates/core/src/audio`):** `AudioDecoder` (Opus 48 kHz mono/stereo,
  decode-time telemetry), `JitterBuffer` (20 ms frames, reorder/PLC/drop late+duplicate/
  overflow), `AbrController`/`DecodeStats` (RTT + decode P50 + queue depth → 1–25 Mbps
  target clamped by the user ceiling), and `AudioSession`/`AudioRuntime` seams covered
  by unit tests without audio hardware.
- **Settings:** `audio_forwarding`, `audio_muted`, `audio_volume` (0–100, default 80),
  `audio_output_device` (≤256 bytes, no control chars), and `max_bitrate_kbps`
  (1000–25000, default 16000) persist in SQLite `app_settings` and apply live via
  `set_app_setting`; PCM gain scales by volume and mutes to
  silence. Forwarding defaults off.
- **Closed-loop ABR:** `AudioSession` emits `FRAME_TYPE_ABR_FEEDBACK` every 5 played
  frames (100 ms) or after congestion and resets feedback state when forwarding is off;
  stream-0 heartbeats measure RTT and are replied to for device-initiated probes.
- **UI:** Settings → Continuity unlocks Audio forwarding; the Continuity drawer exposes
  volume/mute, output-device selection from `list_audio_output_devices`, and the LAN
  bitrate ceiling; the session-menu quick-mute unlocks once forwarding is on. The
  web-preview shim mirrors the desktop capability payload (no native audio playback).

**USB audio parity (#87):** the same Opus 48 kHz capture/decoder/jitter/PLC/ABR/
volume/mute/device stack now runs over the USB encrypted stream. Device→desktop
audio is an append-only bincode `FramePayload::Audio(Ciphertext)` (declaration index
2) with `FrameType::AudioFrame` (index 3), stream id `2`, the s2d key/epoch, and AAD
`openmirror-audio`; the device also sends `FramePayload::Capabilities` (index 3,
`FrameType::CapabilityNegotiation` index 10, stream id `0`, AAD `openmirror-caps`)
carrying its honest `CAPABILITY_AUDIO` bit (API 29+ and `RECORD_AUDIO`, flipped off
if capture initialization fails). `VideoReader::read_incoming()` yields
video/audio/capabilities; the desktop USB session reader selects between incoming
frames and a 20 ms playback tick, feeding `AudioSession` and emitting
`FRAME_TYPE_ABR_FEEDBACK` (`0x0F`) on the USB control envelope (stream id `2`,
control key/AAD). Android validates/tracks ABR feedback only from a trusted desktop
inside the control replay gate; USB has no encoder actuator yet (documented shortcut,
same as LAN — the shared H.264 encoder is deliberately untouched). The desktop emits
`session:capabilities` and disables the session-menu audio row with an explicit
reason when the device reports audio unavailable. Existing LAN audio frames and
settings are unchanged; no plaintext transport or custom crypto was added.

**Still pending:** hardware cross-language verification
(including desktop↔Android LAN control and video smoke, #101 per-device video
settings live USB/LAN apply, persistence and disabled states, real USB
unplug/replug promotion/fallback, cpal output on Windows/macOS, and on-device
Android audio and live ABR), the #101 Gradle test/APK build and CLI
video-setting flags/commands, and
the known file-transfer limit that base64 still crosses IPC (files are held in RAM
while queued or in flight; nothing is persisted across app restarts).

### 3.4 Per-device feature permissions (#92)

Each paired device carries independent switches for screen, control, clipboard,
notifications, file transfer, and audio. The persisted mask is a capability
bitmask with safe defaults `CAPABILITY_VIDEO | CAPABILITY_CONTROL`; clipboard,
notifications, file transfer, and audio default **off**.

- **Desktop:** SQLite `device_permissions` (003, metadata only) stores the mask
  keyed by paired-device fingerprint. `list_paired_devices` returns the
  effective permission object, `set_paired_device_permissions` persists it and
  applies it live to the matching active LAN leg and, once the sealed
  `DeviceIdentity` fingerprint is known, the active USB leg (disabling applies
  immediately; enabling a capability masked out in an already-negotiated LAN
  mask may require reconnect). LAN pairing and saved-endpoint reconnect
  negotiate and install with the stored per-device mask before opening QUIC,
  and every runtime send/receive path re-checks the live switch (clipboard,
  notifications, file transfer plus `FileResume`, control
  touch/key/scroll/keycode/rotate, audio, and video). USB sessions use the safe
  default mask until `DeviceIdentity` reports a fingerprint, then load that
  device's stored mask; cached USB permissions are cleared with USB session
  cleanup so they do not leak across sessions. A disabled capability is
  rejected on the desktop even if the peer requested or sent it.
- **Android:** the same capability mask persists in app-private SharedPreferences
  alongside the single pinned desktop (`DesktopTrust.permissions()`). LAN
  capability negotiation masks Android's advertisement by the switch set
  (untrusted peers see only safe defaults); `QuicLanServer` gates both outbound
  channel sends and inbound channel dispatch (control/clipboard/notifications/
  file transfer/audio/video), and `SocketServer` gates USB video/audio sends,
  inbound control/clipboard events, and the USB capability report. Replacing
  the pinned desktop or forgetting it resets switches to safe defaults; unknown
  bits fail closed.
- **Local-only toggles / USB limitation:** desktop permission toggles update
  desktop SQLite and desktop gates only; they are not synced to Android, whose
  mask stays at its default unless changed locally through
  `DesktopTrust.setPermissions`. Android has one pinned desktop, so its mask is
  effectively that desktop's switch set (no multi-device Android UI yet).
- **UI:** Settings → Devices renders the six switches per paired device, shows
  the effective persisted state, saves through
  `set_paired_device_permissions`, and reverts/reports errors honestly.

## 4. Continuity Safeguards

- **Clipboard echo-loop guard**: Both peers compute `SHA-256(utf8(payload))`. Incoming payloads matching `lastClipboardHash` are ignored and never re-broadcast.
- **Clipboard privacy**: History is strictly volatile (RAM only, never written to SQLite). Pausing stops both read and write sync immediately.
- **Notification privacy**: Mirrored notifications are volatile in-memory only; forwarding to OS notifications requires explicit user permission (`Notification.requestPermission()` / XDG portal).
- **Per-device permissions**: Clipboard, notifications, file transfer, control, audio, and screen are independently switchable per paired device; sensitive switches default off and disabled capabilities are rejected inbound on the receiving peer over LAN and USB. Desktop uses the paired-device mask for LAN and, once `DeviceIdentity` reports a fingerprint, USB (safe defaults until then); desktop toggles do not sync to Android, whose mask stays default unless `DesktopTrust.setPermissions` is called.
- **File transfer isolation**: Chunked file transfers run on background QUIC streams with rate limiting so active video and input remain tear-free and responsive.

## 5. Desktop Backend Event Names (UI Contract)

| Event | Direction | Payload |
|---|---|---|
| `transport:handoff` | Rust → UI | `{ serial, transport: "usb" \| "lan", handoff: "idle" \| "usb_active" \| "lan_fallback" \| "promoting_usb", rttMs? }` (implemented #66/#85; updates active session transport and drawer state) |
| `clipboard:remote` | Rust → UI | `{ text }` (implemented #66, emitted only when clipboard capability is active) |
| `notification:received` | Rust → UI | `{ id, appName, title, body, timestamp, supportsQuickReply }` (implemented #66) |
| `create_lan_pairing_qr` | UI → Rust | `{ host, port, ttlMs? }` → `{ uri, host, port, expiresAtMs }` (implemented #90) |
| `pair_lan_device` | UI → Rust | `{ host, port, label? }` → `{ fingerprint, label, sas, trusted }` (implemented #66) |
| `pair_lan_device_qr` | UI → Rust | `{ uri, label? }` → `{ fingerprint, label, sas, trusted }` (implemented #90) |
| `sync_clipboard` | UI → Rust | `{ text, sha256 }` → `()` (implemented #66) |
| `send_notification_reply` | UI → Rust | `{ id, text }` → `()` (implemented #66) |
| `transfer:update` | Rust → UI | `{ id, name, size, transferred, status: "queued" \| "transferring" \| "paused" \| "completed" \| "error" \| "cancelled", error, path }` (implemented #68/#86) |
| `send_file` | UI → Rust | `{ transferId, fileName, dataBase64, sha256 }` → `()` (validates + queues; implemented #68/#86) |
| `cancel_file_transfer` | UI → Rust | `{ transferId }` → `()` (implemented #68) |
| `pause_file_transfer` | UI → Rust | `{ transferId }` → `()` (implemented #86) |
| `resume_file_transfer` | UI → Rust | `{ transferId }` → `()` (implemented #86) |
| `discover_lan_devices` | UI → Rust | `{ timeoutMs? }` → `[{ fingerprint, label, platform, capabilities, host, port }]` (implemented #65) |
| `list_saved_lan_endpoints` | UI → Rust | `[]` → `[{ fingerprint, label, platform, capabilities, host, port }]` (implemented #65) |
| `save_lan_endpoint` | UI → Rust | `{ fingerprint, label, platform, capabilities, host, port }` (implemented #65) |
| `delete_saved_lan_endpoint` | UI → Rust | `{ fingerprint }` → `bool` (implemented #65) |
| `list_audio_output_devices` | UI → Rust | `[]` → `[{ name, is_default }]` (implemented #70) |
| `list_paired_devices` | UI → Rust | `[]` → `[{ fingerprint, nickname, platform, last_seen_at, preferred_codec, preferred_max_size, preferred_max_fps, preferred_bitrate_kbps, permissions: { clipboard, notifications, file_transfer, control, audio, screen } }]` (implemented #91/#92/#101) |
| `rename_paired_device` | UI → Rust | `{ fingerprint, nickname }` → paired device (implemented #91) |
| `set_paired_device_prefs` | UI → Rust | `{ fingerprint, codec, maxSize, maxFps, bitrateKbps }` → paired device; validates ranges and known capabilities fail-closed, persists, applies live on the matching active leg (implemented #91/#101) |
| `set_paired_device_permissions` | UI → Rust | `{ fingerprint, permissions: { clipboard, notifications, file_transfer, control, audio, screen } }` → paired device; persists SQLite mask and applies live to the matching active LAN leg or identified USB leg (disabled live; already-negotiated LAN enable may need reconnect; desktop-only, no Android sync; implemented #92/#101) |
| `get_device_video_capabilities` | UI → Rust | `{ fingerprint }` → `{ fingerprint, serial, codecs: [{ codec, maxWidth, maxHeight, maxFps, minBitrateKbps, maxBitrateKbps }] } \| null` (in-memory last report; implemented #101) |
| `session:video-capabilities` | Rust → UI | `{ fingerprint \| null, serial \| null, codecs: [...] }` emitted on USB/LAN capability report (implemented #101) |
| `forget_paired_device` | UI → Rust | `{ fingerprint }` → `bool`; removes the OS-keychain trust pin first, then the registry row and permission row (implemented #91/#92) |
| `list_session_history` | UI → Rust | `{ limit? }` → `[{ id, device_id, transport, started_at, ended_at, disconnect_reason }]` (implemented #91) |
