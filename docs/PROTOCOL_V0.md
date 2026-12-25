# OpenMirror Wire Protocol v0

Status: **draft-as-existing contract**. This document describes the wire
contract implemented in the tree today across USB and LAN. It does not
introduce new behavior; where the implementation changes, update this
document in the same change. Wire bytes are append-only: existing frame
types, variant indices, stream IDs, and capability bits never get renumbered.

Source of truth for code-level constants:

- Capabilities and protocol versions: [`protocol/v0/capabilities.json`](../protocol/v0/capabilities.json)
  (generates `crates/core/src/protocol/capabilities_generated.rs`,
  `android-server/.../CapabilitiesGenerated.kt`,
  `ios-app/OpenMirrorApp/Protocol/CapabilitiesGenerated.swift`).
- Golden bytes: [`crates/core/tests/crypto-vectors.json`](../crates/core/tests/crypto-vectors.json)
  and [`crates/core/tests/wire-constants.json`](../crates/core/tests/wire-constants.json).
- Implementation notes and pending hardware work: [`PHASE_2_LAN_PROTOCOL.md`](PHASE_2_LAN_PROTOCOL.md).

## 1. Conventions

- All multi-byte integers are little-endian unless stated otherwise.
- Variable-length payloads use bincode's default layout: fixed-width
  integers, `u64` length prefixes, `u32` enum variant tags, `u8` bool/Option
  tags. UTF-8 strings are validated strictly.
- Every decoder is fail-closed: lengths are checked against the field cap and
  remaining input before allocation; truncation, trailing bytes, invalid
  UTF-8, invalid tags, and out-of-range values reject the frame.
- No plaintext data path exists for video, input, clipboard, notifications,
  audio, or files. Both transports AEAD-encrypt payloads.

## 2. Crypto and pairing

- Identity and session key exchange: X25519 (`crates/core/src/crypto`).
  Public keys are 32 raw bytes.
- Key derivation: HKDF-SHA256 with salt `openmirror-v1`.
  - Epoch 0 info strings: `openmirror-v1-d2s-enc` (desktop → device) and
    `openmirror-v1-s2d-enc` (device → desktop), 32-byte keys.
  - Epoch N > 0 info strings: `openmirror-v1-d2s-enc-eN` /
    `openmirror-v1-s2d-enc-eN`.
- AEAD: ChaCha20-Poly1305, 12-byte nonce, 16-byte tag.
- SAS: `SHA-256(sorted(local_pub || peer_pub))`; the first 6 bytes render as
  6 words from the 256-word list on desktop (48 bits) or 12 hex characters on
  Android. Both peers derive the same digest because keys are sorted.
- Trust is TOFU with SAS confirmation. A first pairing keeps all data channels
  locked until the user confirms the SAS; a trusted reconnect must match the
  pinned peer key or fails closed. Keys are stored in the OS keychain, never
  in SQLite.
- QR pairing is the optional first-pairing path (PRD F3.8, §2.3): a
  single-use 128-bit secret in the QR URI authenticates an HMAC proof bound
  to both X25519 identities. SAS/TOFU remains the fallback and existing
  sessions without a QR offer are unchanged.

### 2.1 USB handshake

1. ADB forwards device TCP port `tcp:<port>` to desktop `127.0.0.1:<port>`
   (ADB server port `5037`).
2. Both sides exchange `[4B LE len=32][32B X25519 public key]`; any other
   length fails closed.
3. Both sides derive `d2s`/`s2d` epoch-0 keys and the SAS.
4. Desktop sends `SESSION_INFO` (`0x05`) once, encrypted on the control
   stream.

### 2.2 LAN handshake (QUIC)

- ALPN `openmirror/2`; default port `7200` (per saved endpoint).
- TLS uses an ephemeral self-signed certificate and is not the identity;
  peer identity comes from the app-layer X25519 handshake.
- Stream `0` starts with channel byte `0`, then `[4B LE len=32][32B X25519
  public key]` in each direction.
- Keys and SAS are derived exactly as USB (epoch 0). Both sides then exchange
  `CapabilityNegotiation` (`0x0D`) as plaintext `[4B len][4B type][payload]`
  stream-0 frames and intersect capability masks fail-closed.
- Optional QR pairing: when the desktop has a QR offer and the device is in
  pairing mode, the device sends `FRAME_TYPE_PAIRING_PROOF` (`0x11`) and the
  desktop replies with `FRAME_TYPE_PAIRING_ACK` (`0x12`) on stream `0` after
  capability negotiation. A verified proof unlocks both sides without the SAS
  prompt; without a pairing mode the handshake is byte-for-byte unchanged.
- After capability negotiation (and after QR proof/ack when pairing mode is
  active), the Android device reports its probed encoder bounds on stream `0`
  with `FRAME_TYPE_VIDEO_CAPABILITIES` (`0x13`) only when `CAPABILITY_VIDEO`
  was negotiated and the session is authorized; first-pairing sessions resend
  the report after the user confirms trust. The desktop selects codec/quality
  on stream `0` with `FRAME_TYPE_VIDEO_SETTINGS` (`0x14`) only when the session
  is authorized and `CAPABILITY_VIDEO` was negotiated. Malformed, out-of-range,
  or unsupported settings fail closed without changing the running encoder.
  The desktop stores `VideoCapabilities` per device fingerprint, emits
  `session:video-capabilities`, and sends negotiated persisted per-device
  prefs after authorization; live pref edits are clamped against the known
  capabilities and fail closed. Capability reports received before desktop SAS
  confirmation are held in the session task and committed only after unlock;
  unauthenticated, malformed, or unsupported capability/settings frames never
  mutate shared state or reach the UI.
- Known limit: one X25519 key per peer per connection (identity-key driven),
  so app-layer forward secrecy relies on the QUIC TLS ephemeral ECDHE; a
  dual-key handshake would be a protocol revision.
- The iOS skeleton in this tree is not buildable or verified and is not part
  of the conformance contract.

### 2.3 QR pairing URI and proof

The desktop displays a QR code encoding this URI (UTF-8, no whitespace):

```text
openmirror://pair?v=1&host=<host>&port=<port>&pk=<b64url>&secret=<b64url>&exp=<unix-ms>
```

| Field | Rule |
|---|---|
| `v` | `1` (exact version, unsupported versions reject). |
| `host` | Target LAN host, 1..=255 UTF-8 bytes; no control/whitespace or `/`, `\`, `?`, `#`, `&`, `=`, `%`; no escaping/normalization. |
| `port` | Decimal `1..=65535`. |
| `pk` | Desktop X25519 public key: canonical unpadded base64url of exactly 32 bytes. |
| `secret` | Single-use 128-bit random secret: canonical unpadded base64url of exactly 16 bytes. |
| `exp` | Decimal Unix time in milliseconds; non-zero and compared against current wall clock (`now >= exp` is expired). |

Parsing is strict and fail-closed: exactly six query fields, each known key
once (order-independent), no extra fields, canonical unpadded base64url
(no `=`), and no log/persist of the secret or full URI. Default TTL is 120 s
and maximum TTL 600 s (`QR_PAIRING_DEFAULT_TTL_MS` /
`QR_PAIRING_MAX_TTL_MS`); offers with TTL 0 or above the max reject.

HMAC-SHA256 message layout (domain-separated, 32+32+8 fixed bytes):

```text
"openmirror-qr-pair-v1" || desktop_pub(32) || device_pub(32) || exp_le64(8)
```

`HMAC-SHA256(secret, message)` is carried as a stream-0 pairing proof payload
`[1B version=1][32B HMAC]` (33 bytes, `FRAME_TYPE_PAIRING_PROOF = 0x11`).
The device (QUIC server) generates the proof using its actual handshake
X25519 public key and the desktop public key from the QR; the desktop
(QUIC client) verifies it in constant time against the presented peer key
and replies with `FRAME_TYPE_PAIRING_ACK = 0x12` payload `[1B version=1]`
(1 byte). A different desktop identity, wrong proof, wrong ACK, replayed
proof/offer, expired offer, or wrong proof version rejects the handshake.

Pairing-mode rules (both sides):

- Only one successful proof per offer; success consumes the offer and exits
  pairing mode. A replayed proof/handshake is rejected (`Inactive`).
- `now >= exp` exits pairing mode (`Expired`); mode never accepts after
  expiry even if a valid proof was computed earlier.
- Failed identity/proof attempts count toward a fixed limit (default 5);
  reaching the limit exits pairing mode (`TooManyAttempts`) and rejects even
  a later correct proof.
- Pairing frames (`0x11`/`0x12`) are only valid during the pairing-mode
  handshake; outside pairing mode they are rejected, never treated as data.
- Successful QR pairing pins both identities end-to-end: desktop persists
  the device key before unlock; device pins the desktop key and authorizes
  data channels without the SAS prompt. Android's per-connection ephemeral
  device identity remains the documented limitation until persistent Android
  identity keys land.

## 3. Framing

### 3.1 USB frame envelope

The USB socket is a byte stream of length-prefixed frames:

```text
Video (device → desktop):  [4B LE len][bincode Frame]
```

`Frame` is `{ frame_type: FrameType, seq: u64, timestamp_us: u64,
stream_id: u32, payload: FramePayload }`; `FrameType` bincode discriminants
stay declaration-order (`VideoFrame = 0`, `ControlEvent = 1`, existing variants
unchanged). Ticket #101 appends `VideoCapabilities` at declaration index `13`
(raw enum value `0x13`) with `FramePayload::VideoCapabilities` variant `4`, and
`DeviceIdentity` at declaration index `14` (raw enum value `0x15`) with
`FramePayload::DeviceIdentity` variant `5`. Both are device → desktop bincode
`Frame`s carrying one sealed `Ciphertext`; the payload is sealed with the s2d
key/epoch on stream id `0` (`STREAM_ID_HANDSHAKE`), AAD `openmirror-caps`, and
the stream-0 replay guard. `VideoCapabilities` decodes the bincode
`VideoCapabilities` payload (§4); `DeviceIdentity` reveals strict UTF-8 exactly
16 lowercase hex characters (a discovery fingerprint, never an authentication
credential). Malformed, wrong-stream, replayed, non-hex/non-UTF-8, unsupported,
truncated, or trailing-byte payloads fail closed. Maximum frame body
`MAX_FRAME_SIZE` = 4 MiB; decoder buffer cap 8 MiB.

Encrypted desktop ↔ device envelopes (control, session info, and LAN data
streams) use:

```text
[4B total_len][4B frame_type][4B epoch][8B seq][4B stream_id]
[4B ct_len][ct][16B tag]
```

`total_len` counts every byte after the length prefix; `ct_len` is the
ciphertext length without the tag. The legacy USB control envelope keeps
`stream_id = 2` (`CONTROL_STREAM_ID`); video uses `stream_id = 1`
(`VIDEO_STREAM_ID`). Ticket #101 desktop → device live video settings use raw
control-envelope frame type `0x14` (`FRAME_TYPE_VIDEO_SETTINGS`) on that
control stream (`stream_id = 2`), with the control key/epoch, AAD
`openmirror-control`, and the same monotonic sequence/replay space as desktop
control frames; the payload is bincode `VideoSettings` (§4).

### 3.2 LAN streams and framing

Each peer-initiated bidirectional QUIC stream starts with one channel byte
`0..=6` (see §6). Data channels (`1..=6`) then carry
`[4B LE len][envelope]` frames using the encrypted envelope above with
`stream_id = channel`, `epoch = 0` (a transport transition opens a new QUIC
connection), and max body `MAX_ENVELOPE_BYTES` = 4 MiB.

Stream `0` after the public-key exchange carries plaintext
`[4B len][4B frame_type][payload]` control frames only: capability
negotiation (`0x0D`), heartbeat (`0x0E`), ABR feedback (`0x0F`), handoff ack
(`0x10`), during a pairing-mode handshake QR pairing proof/ack
(`0x11`/`0x12`), device video capability report (`0x13`), and authorized
desktop video settings (`0x14`). Stream `0` never carries mirror, input,
clipboard, notification, or file payloads.

Stream `1` (video) envelopes are `0x02` with an AEAD-sealed bincode
`QuicVideoFrame` payload (layout and bounds in §4); the sealed envelope must
fit the 4 MiB cap. Video frames are sent only after SAS/TOFU authorization and
a negotiated `CAPABILITY_VIDEO`, and only while the desktop has the stream
attached. The desktop advertises `CAPABILITY_VIDEO` only when its ffmpeg
decode/render sink is attached and validates every field/length again before
feeding `Renderer::feed_nal`; a frame on the wrong stream/frame type or with
invalid fields is dropped before render.

### 3.3 AEAD rules

- Nonces:
  - Epoch 0: `[8B BE seq][4B BE stream_id]`.
  - Epoch N > 0: `[4B BE epoch][4B BE stream_id][4B BE seq_lo32]`
    (sequence must stay within `u32::MAX`).
- Associated data:
  - USB video: `openmirror-video`.
  - USB control/session-info: `openmirror-control`.
  - USB audio and sealed capability/identity frames: `openmirror-audio` and
    `openmirror-caps` (stream id `0`).
  - LAN data channels: `openmirror-lan-v1:<channel>`.
- Replay protection: per `(epoch, stream_id)` monotonic sequence numbers;
  duplicate or out-of-order frames are rejected before decryption. LAN
  channels start at sequence `0`; USB desktop control sequences start at `1`.
- A nonzero epoch on LAN, wrong channel, malformed envelope, or AEAD failure
  fails closed.

### 3.4 Key epochs (USB)

- `REKEY_THRESHOLD` = 10,000,000 transmitted control frames (control and
  session-info only; video is not counted).
- Desktop sends `ControlEvent::Rekey { new_epoch }` under the current epoch,
  then installs keys for the new epoch. Receiver keeps the previous epoch for
  a grace window of `GRACE_FRAMES` = 64 frames.
- Each transport transition on handoff opens a fresh leg and increments the
  epoch.

## 4. Frame types

Raw envelope `frame_type` values are append-only.

| Type | Constant | Payload and bounds |
|---|---|---|
| `0x02` | `VideoFrame` | USB (§3.1): bincode `Frame` with `VideoFrame { seq: u64, timestamp_us: u64, codec: u8, is_keyframe: bool, width: u32, height: u32, data: Ciphertext }`. LAN stream `1` (§3.2): AEAD-sealed bincode `QuicVideoFrame { seq: u64, timestamp_us: u64, codec: u8, is_keyframe: bool, width: u32, height: u32, data: Vec<u8> }`; `codec 0` = H.264, `codec 1` = H.265/HEVC (reported only when supported by the device/hardware); width/height > 0; `data` and payload bounds in §10. Device → desktop. |
| `0x03` | `ControlEvent` | bincode `ControlEvent` (see §5), AEAD-sealed on the control stream. |
| `0x05` | `SESSION_INFO_FRAME_TYPE` | UTF-8 display name, 1..=64 bytes, non-blank, no control chars; plaintext is the name itself, encrypted under the control key/stream/AAD. Sent once by desktop. |
| `0x06` | `FRAME_TYPE_AUDIO` | `seq: u64`, `timestamp_us: u64`, `sample_rate_hz: u32` (= 48000), `channels: u8` (1..=2), `opus: Vec<u8>` (1..=8192 bytes). |
| `0x07` | `FRAME_TYPE_NOTIFICATION` | `id: u64`, `app_name: str` (1..=128 bytes), `title: str` (0..=256), `body: str` (0..=4096), `timestamp_ms: u64`, `supports_quick_reply: bool`, `icon: Option<Vec<u8>>` (when present 1..=65536). |
| `0x08` | `FRAME_TYPE_NOTIFICATION_REPLY` | `notification_id: u64`, `text: str` (1..=4096 bytes). |
| `0x09` | `FRAME_TYPE_FILE_TRANSFER_HEADER` | `transfer_id: u64`, `file_name: str` (1..=255 bytes; not `.`/`..`, no controls, `/`, or `\`), `total_size: u64`, `chunk_size: u32` (1..=262144), `resume_offset: u64` (≤ `total_size`), `sha256: [u8; 32]`. |
| `0x0A` | `FRAME_TYPE_FILE_CHUNK` | `transfer_id: u64`, `offset: u64`, `data: Vec<u8>` (1..=262144 bytes; `offset + len` must not overflow `u64`). |
| `0x0B` | `FRAME_TYPE_FILE_RESUME` | `transfer_id: u64`, `next_offset: u64`. |
| `0x0C` | `FRAME_TYPE_FILE_HASH` | `transfer_id: u64`, `offset: u64`, `sha256: [u8; 32]`. |
| `0x0D` | `FRAME_TYPE_CAPABILITY_NEGOTIATION` | `protocol_version: u16` (1..=2), `capabilities: u32` (known bits only), `display_name: str` (1..=64 bytes, non-blank, no controls). |
| `0x0E` | `FRAME_TYPE_HEARTBEAT` | `seq: u64`, `timestamp_us: u64`, `reply_to: Option<u64>`. |
| `0x0F` | `FRAME_TYPE_ABR_FEEDBACK` | `seq: u64`, `rtt_us: u32` (≤ 60,000,000), `decode_p50_us: u32` (≤ 60,000,000), `target_bitrate_kbps: u32` (1000..=25000). |
| `0x10` | `FRAME_TYPE_HANDOFF_ACK` | Fixed 11 bytes: `[1B version=1][1B transport: 0=USB, 1=LAN][1B accepted: 0/1][8B LE session_id]`; `session_id ≤ i64::MAX`. Plaintext on stream `0`. |
| `0x11` | `FRAME_TYPE_PAIRING_PROOF` | QR pairing only, stream `0` during handshake: fixed 33 bytes `[1B version=1][32B HMAC-SHA256]` (§2.3). |
| `0x12` | `FRAME_TYPE_PAIRING_ACK` | QR pairing only, stream `0` during handshake: fixed 1 byte `[1B version=1]`. |
| `0x13` | `FRAME_TYPE_VIDEO_CAPABILITIES` | Stream `0`, device → desktop, plaintext inside QUIC TLS; sent only after capability negotiation/QR ack, authorization, and only when `CAPABILITY_VIDEO` was negotiated (resent on first-pairing trust). Bincode `VideoCapabilities { codecs: Vec<VideoCodecSupport> }` with 0..=2 unique codecs; each support is `{ codec: u8 (0=H.264, 1=H.265), max_width: u32 (1..=8192), max_height: u32 (1..=8192), max_fps: u16 (1..=120), min_bitrate_kbps: u32 (1000..=25000), max_bitrate_kbps: u32 (1000..=25000, ≥ min) }`. H.265 is advertised only for a hardware encoder; unsupported codecs/configs are omitted rather than mis-reported. |
| `0x14` | `FRAME_TYPE_VIDEO_SETTINGS` | Stream `0` on LAN, desktop → device; accepted only after authorization and only when `CAPABILITY_VIDEO` was negotiated. On USB this same raw frame type is carried on the encrypted control envelope (§3.1) and accepted only when the desktop is TOFU-authorized and the payload passes replay/AEAD validation, decoding, and the advertised-capabilities check. Bincode `VideoSettings { codec: u8 (0=H.264, 1=H.265), max_size: u32 (0 = native/no scaling, or 64..=8192 long-edge cap), max_fps: u16 (1..=120), bitrate_kbps: u32 (1000..=25000) }`. Settings must fit the reported `VideoCapabilities` for the selected codec; invalid, unauthorized, unsupported, truncated, or trailing-byte payloads fail closed and leave the running encoder unchanged. |

Ticket #101 USB bincode `Frame` additions (append-only, declaration indices
`13`/`14`; payload variants `4`/`5`): `FrameType::VideoCapabilities` /
`FramePayload::VideoCapabilities` carries `VideoCapabilities::encode()` bytes
(device → desktop), and `FrameType::DeviceIdentity` /
`FramePayload::DeviceIdentity` carries the strict UTF-8 16-lowercase-hex
discovery fingerprint so per-device registry prefs apply over USB. Both are
sealed with `openmirror-caps` on stream `0` (s2d key/epoch, replay-guarded);
Android `SocketServer` sends them after the USB handshake and omits the
capability frame when its probed capability list is empty. Connect-time and
live-apply negotiation: the desktop reads persisted prefs and clamps them via
`VideoCapabilities` (`max_size` stays native when requested as `0` or when the
encoder edge is below `64`, otherwise it is clamped to
`64..=max(width,height)`; FPS clamped to the selected codec's `max_fps`;
bitrate clamped to `min..=max_bitrate_kbps`; requested codec falls back to the
first advertised codec when unsupported).
Protocol-invalid persisted values are rejected; a settings update is validated
against known capabilities before persistence and then sent live only to the
active matching USB/LAN leg; the device applies validated settings fail-closed,
so rejected updates leave the running encoder unchanged.

`KNOWN_CAPABILITIES` currently equals `0x3F` (all six bits below).

## 5. Control events

`ControlEvent` bincode variant indices are append-only:

| Variant | Name | Fields |
|---|---|---|
| `0` | `Touch` | `pointer_id: i32`, `action: u8` (0=Down, 1=Up, 2=Move, 3=Cancel), `x: f32`, `y: f32`, `pressure: f32`, `timestamp_us: u64`. |
| `1` | `Key` | `keycode: u32`, `action: u8` (0=Down, 1=Up), `character: Option<char>`, `modifiers: u32`, `timestamp_us: u64`. `modifiers` carries Android `KeyEvent` meta-state bits (allowed mask `0x7770FF`). |
| `2` | `Scroll` | `hscroll: f32`, `vscroll: f32`, `timestamp_us: u64`. |
| `3` | `Rotate` | `rotation: i32`, `timestamp_us: u64`. |
| `4` | `Rekey` | `new_epoch: u32`. |
| `5` | `Clipboard` | `text: String`; strict UTF-8, 1..=262,144 bytes inclusive; invalid/empty/oversized/truncated/trailing input fails closed. |
| `6` | `Text` | `text: String`; strict UTF-8, 1..=4,096 bytes inclusive; invalid/empty/oversized/truncated/trailing input fails closed. |
| `7` | `MultiTouch` | `pointers: Vec<TouchPointer>` (1..=10; each `pointer_id: i32` 0..=31 unique, `action: u8` 0=Down/1=Up/2=Move/3=Cancel, `x: f32`, `y: f32` finite and ≥ 0, `pressure: f32` finite 0..=1), `timestamp_us: u64`. Bincode layout: `[4B variant=7][8B LE count][count × 20B pointer][8B LE timestamp_us]` = `20 + 20 × count` bytes (40..=220 B); count is checked before allocation and exact length is required. |
| `8` | `DeviceControl` | `action: u8` (0=screen_off, 1=stay_awake_on, 2=stay_awake_off, 3=power, 4=volume_up, 5=volume_down), `timestamp_us: u64`. Kind-only payload (16 B canonical, action 0..=5); no content or user data. |
| `9` | `InputMode` | `mode: u8` (0=injected default, 1=optional physical UHID keyboard/mouse via the shell helper), `timestamp_us: u64`. Canonical 16 B: `[4B variant=9][4B LE mode][8B LE timestamp_us]`; mode outside 0..=1 fails closed. Creation/destruction requires the token-authenticated helper and a trusted session. |
| `10` | `RelativeMouse` | `dx: i16`, `dy: i16`, `buttons: u8` (8-button bitmap, bit 0 left, 1 right, 2 middle, 3 back, 4 forward), `timestamp_us: u64`. Canonical 17 B: `[4B variant=10][2B LE dx][2B LE dy][1B buttons][8B LE timestamp_us]`; signed deltas and all button bits are valid, and the helper drops relative mouse events unless physical HID mode is active. |

Android key injection: the helper derives `repeatCount` from consecutive
`Key` Down events for the same keycode (Up or a different key resets), passes
`modifiers` as `KeyEvent.metaState`, and injects Down events with a `character`
as bounded Unicode text (`ACTION_MULTIPLE`/`KEYCODE_UNKNOWN`) with Up as a
no-op. `Text` inserts the bounded string the same way. Injected text content is
never logged.

Clipboard echo-loop guard: both peers keep `SHA-256(utf8(text))` in RAM only
and drop echoes; no clipboard content is persisted. Desktop sends clipboard
events only after the control stream is authorized (SAS verified/trusted).

On Android LAN channel `3`, `ControlEvent` variants `0` (Touch), `1` (Key,
including raw keycodes and character/modifier fields), `2` (Scroll), `6`
(Text), `7` (MultiTouch), `8` (DeviceControl: screen off, stay awake
on/off, power, volume up/down), `9` (InputMode: injected vs optional physical
UHID), and `10` (RelativeMouse) reach the shell-UID injector only after the
session is authorized (TOFU/SAS), `CAPABILITY_CONTROL` was negotiated, the
envelope is epoch `0` with frame type `0x03`, and the per-channel replay window
accepts the sequence. The Android dispatcher validates exact canonical lengths
(Touch 32 B, Key 25..=29 B with strict UTF-8 `Option<char>`, Scroll 20 B, Text
12 + 1..=4,096 B, MultiTouch `20 + 20 × N` B for `N = 1..=10`, DeviceControl
16 B with action `0..=5`, InputMode 16 B with mode `0..=1`, RelativeMouse
17 B), enum action ranges, modifier mask `0x7770FF`, unique
pointer ids in `0..=31`, non-negative finite touch coordinates, `pressure` in
`0..=1`, finite scroll values, positive keycodes, and bounded strict UTF-8
text; malformed, truncated, trailing-byte, pre-trust, unnegotiated, replayed,
and non-injection variants (`3`/`4`/`5`) fail closed. MultiTouch variant `7`
drives multi-pointer Android `MotionEvent`s
(`ACTION_DOWN`/`ACTION_POINTER_DOWN`/`ACTION_MOVE`/`ACTION_POINTER_UP`/
`ACTION_UP`/`ACTION_CANCEL`) for pinch/zoom and two-finger gestures; the
existing single-touch variant `0` path is unchanged.

**Optional physical HID input (UHID, #104):** the session menu toggles
"Use physical HID input" / "Use injected input", which sends `InputMode`
behind the same SAS/live-session gate. With UHID selected the shell-UID helper
creates boot-style keyboard and relative mouse devices through `/dev/uhid`
(`UHID_CREATE2`), maps the shared Android keycodes to HID usages for hardware
key events, and emits relative mouse deltas/button bitmaps. Unicode `Text`,
touch, scroll, and device-control events remain on the injected path; keys
whose Android keycode has no HID usage (for example raw Home/Back/Recents)
fall back to injection. If `/dev/uhid` is unavailable, permission-denied, or
device creation fails, the helper rolls back any partial device and keeps
injecting honestly (the desktop cannot read a helper reply over the write-only
loopback protocol, so status is log-only). HID devices exist only after the
helper token authenticates and an authorized trusted session sends
`InputMode(Uhid)`; `InputMode(Injected)`, helper socket loss, and USB/LAN
trusted-session loss disable/destroy them. No HID report, token, or session
key is logged. OEM kernels that omit `/dev/uhid` or apps that still reject
synthetic HID input remain unsupported and need hardware verification.

On the desktop side, `send_touch`, `send_key`, `send_scroll`, `send_keycode`,
`send_text`, `send_input_mode`, and `send_relative_mouse` route over the active
LAN session's channel `3` when one is installed. `send_key` validates the meta-state mask and accepts an optional
single-Unicode-scalar character; unmapped keys with a printable character send
`ControlEvent::Text` on Down with a paired no-op Up, and `send_text` enforces
the 1..=4,096 UTF-8 byte cap (IME composition commits). The desktop LAN send
path still requires SAS verification, rejects sends (no silent USB fallback)
when the LAN leg's `CAPABILITY_CONTROL` channel is unauthorized, keeps
canvas→device coordinate and key mappings single-source (`map_touch_coords`,
`map_keycode`), and accepts raw keycodes only from the `{3, 4, 187}` whitelist.
Without a LAN session the same commands retain their USB behavior. Loopback
tests cover verified Touch/Key/Scroll/raw-keycode/Text sends end-to-end plus
modifiers, characters, repeats, and unverified/stopped/missing-session
rejection; hardware cross-language verification remains pending.

## 6. Streams

| Stream / channel | Type | Direction | Priority | Capability |
|---|---|---|---|---|
| `0` | Handshake & control | Bidirectional | 0 | — |
| `1` | Video (H.264/H.265 NAL units, `codec` 0/1, CBR, 0 B-frames, 1–25 Mbps, probed max dimensions/FPS) | Device → Desktop | 1 | `CAPABILITY_VIDEO` |
| `2` | Audio (Opus 48 kHz, 20 ms frames, jitter buffer) | Device → Desktop | 2 | `CAPABILITY_AUDIO` |
| `3` | Input control | Desktop → Device | 0 | `CAPABILITY_CONTROL` |
| `4` | Clipboard | Bidirectional | 4 | `CAPABILITY_CLIPBOARD` |
| `5` | Notifications + quick reply | Bidirectional | 4 | `CAPABILITY_NOTIFICATIONS` |
| `6` | File transfer (256 KiB default chunks, resumable, SHA-256, 1–25 Mbps pacing, 16 GiB max) | Bidirectional | 6 | `CAPABILITY_FILE_TRANSFER` |

Sending on a LAN channel whose capability was not negotiated fails closed.
Per-device permission switches additionally gate both directions as described
in §7.1. ABR feedback targets are clamped to 1–25 Mbps and the persisted
`max_bitrate_kbps` ceiling; default start 16,000 kbps. The Android LAN server
applies accepted targets to a dedicated LAN video encoder (resetting on session
authorization and clamping live ceiling changes); invalid/replayed feedback is
rejected and the separate USB encoder is never affected.

## 7. Capability negotiation and registry

`CapabilityNegotiation` carries `protocol_version` (1..=2; current `2`),
`capabilities`, and `display_name`. Both messages are validated, then
`negotiated = local & remote & KNOWN_CAPABILITIES`.

Capability IDs and values live in one machine-readable source,
[`protocol/v0/capabilities.json`](../protocol/v0/capabilities.json). Generated
constants must not be hand-edited:

| Bit | Mask | Constant | TXT name |
|---|---|---|---|
| 0 | 1 | `CAPABILITY_VIDEO` | `video` |
| 1 | 2 | `CAPABILITY_AUDIO` | `audio` |
| 2 | 4 | `CAPABILITY_CONTROL` | `control` |
| 3 | 8 | `CAPABILITY_CLIPBOARD` | `clip` |
| 4 | 16 | `CAPABILITY_NOTIFICATIONS` | `notif` |
| 5 | 32 | `CAPABILITY_FILE_TRANSFER` | `file` |

Generated outputs:

- Rust: `crates/core/src/protocol/capabilities_generated.rs`
- Kotlin: `android-server/server-apk/src/main/java/com/openmirror/server/CapabilitiesGenerated.kt`
- Swift: `ios-app/OpenMirrorApp/Protocol/CapabilitiesGenerated.swift`

Regenerate after editing the registry:

```sh
cargo test -p openmirror-core --test capability_registry --features test-utils generate_capability_constants
```

Unknown capability bits fail closed on the wire and in discovery.

### 7.1 Per-device feature permissions (#92)

Each paired device has independent switches for clipboard, notifications, file
transfer, control, audio, and screen, stored as a capability bitmask. **Safe
defaults:** `CAPABILITY_VIDEO | CAPABILITY_CONTROL` (screen and control on);
`CAPABILITY_CLIPBOARD`, `CAPABILITY_NOTIFICATIONS`, `CAPABILITY_FILE_TRANSFER`,
and `CAPABILITY_AUDIO` default **off**.

- **Enforcement is receiving-side.** A disabled capability is rejected on the
  receiving peer even if the peer advertises or sends it. Capability negotiation
  masks the local advertisement with the effective permission mask, and every
  data path re-checks the local switch before send/receive:
  - Desktop LAN: `sync_clipboard`, `send_notification_reply`, `send_file`,
    control sends (`send_touch`/`send_key`/`send_keycode`/`send_scroll`/
    `send_rotate`), inbound clipboard/notifications, inbound file transfer and
    `FileResume`, LAN audio, and LAN video are gated.
  - Android LAN: negotiated capabilities and outbound `send`/`sendVideo`/
    `sendAudio`/`sendClipboard`/`sendNotification`/`sendFile` require the
    pinned desktop's switch; inbound `CONTROL`/`CLIPBOARD`/`NOTIFICATIONS`/
    `FILE_TRANSFER`/`AUDIO`/`VIDEO` require it as well.
  - Android USB: `SocketServer` gates video/audio sends and inbound
    control/clipboard events (including rotate/rekey) and masks its capability
    report by the persisted switch. Untrusted peers see only safe default
    capabilities until the desktop pin is confirmed.
  - Desktop USB: video/audio reads and control sends use the safe defaults
    (`VIDEO | CONTROL`); sensitive features stay off unless the device is
    associated with an active paired-device session.
- **Persistence / reset.** Desktop stores the mask in SQLite
  `device_permissions` keyed by the paired-device fingerprint; Android stores
  it in app-private SharedPreferences alongside the single pinned desktop.
  Switch edits apply live to the active LAN session. Forgetting a device
  deletes its permission row and resets the mask to safe defaults; on Android
  `DesktopTrust.forget()` also resets it, and pinning a different desktop
  resets it on replacement. Unknown capability bits fail closed to defaults.
- **Known limitation (technical debt):** the desktop has no stable USB
  device-to-paired-device fingerprint mapping (Android USB and LAN handshakes
  use an ephemeral X25519 key, and the USB serial is not a paired fingerprint),
  so desktop USB sessions use the safe default permission mask rather than a
  per-device row. Add a USB identity mapping when Android persists a device
  identity key. Android has one pinned desktop, so its persisted mask is the
  switch set for that desktop (no multi-device selector yet).

## 8. LAN discovery (mDNS)

- Service: `_openmirror._tcp.local`, default port `7200`.
- TXT records: `v` (protocol version 1..=2), `plat` (`android` | `ios`),
  `fp` (16 lowercase hex chars; truncated SHA-256 discovery hint only — never
  authenticates), `caps` (comma-separated TXT names above; empty = none).
- Bounds before allocation: ≤ 16 TXT records, keys ≤ 32 bytes, values ≤ 256
  bytes, labels ≤ 64 bytes, hosts ≤ 255 bytes, port 1..=65535. Missing or
  duplicate known keys, unknown platforms/capabilities, out-of-range versions,
  and foreign service types fail closed; unknown TXT keys are ignored.

## 9. USB ↔ LAN handoff

Handoff ack (`0x10`) is plaintext on stream `0`. The state machine
(`crates/core/src/transport/handoff.rs`) preserves the session ID across
transitions and never drops the mirror window; each new leg increments
`key_epoch` and re-keys. USB is preferred when both transports are available.
See [`PHASE_2_LAN_PROTOCOL.md`](PHASE_2_LAN_PROTOCOL.md) §2 for the transition
table.

Live desktop wiring (#85): `start_raw_session` enters `promoting_usb` before a
USB probe when a LAN leg is active and emits `usb_active` only after the first
frame succeeds. A failed promotion emits `lan_fallback` for the still-live LAN
leg, or `idle` plus `session:ended` when no LAN leg is live. USB reader loss
falls back to the live LAN leg or reconnects the newest saved, trusted,
pinned LAN endpoint within a bounded connect timeout; with neither available it
emits `idle` and `session:ended`. Every transition is logged as a structured
`session handoff audit` tracing entry (`session_id`, `key_epoch`, `rekey`,
`serial`, `transport`, `handoff`), and the UI updates the active session
transport badge and Continuity drawer state from `transport:handoff` (`idle`
marks the session disconnected). Hardware cross-language verification remains
pending.

## 10. Fail-closed bounds summary

| Item | Bound |
|---|---|
| USB frame body | 4 MiB (`MAX_FRAME_SIZE`); decoder buffer 8 MiB |
| LAN envelope body | 4 MiB (`MAX_ENVELOPE_BYTES`) |
| LAN video payload | bincode `QuicVideoFrame` `data` 1..=4,194,230 bytes (34 B header + data = 1..=4,194,264 B plaintext), sealed envelope ≤ 4 MiB; `codec` 0/1; width/height > 0 |
| USB video capabilities/identity | bincode `FrameType` indices 13/14, `FramePayload` variants 4/5; stream 0 sealed `openmirror-caps`; identity exactly 16 lowercase hex UTF-8 |
| Video capabilities (`0x13`) | 0..=2 unique codecs (0/1); max width/height 1..=8192; max FPS 1..=120; bitrate bounds 1,000..=25,000 kbps with min ≤ max |
| Video settings (`0x14`) | codec 0/1; `max_size` 0 or 64..=8192; `max_fps` 1..=120; `bitrate_kbps` 1,000..=25,000 kbps; must fit reported per-codec `VideoCapabilities`; USB requires TOFU-authorized replay/AEAD validation, LAN requires authorization and negotiated `CAPABILITY_VIDEO` |
| Session-info / negotiation display name | 1..=64 UTF-8 bytes, non-blank, no controls |
| Clipboard text | 1..=262,144 UTF-8 bytes |
| Text input (`ControlEvent::Text`) | 1..=4,096 UTF-8 bytes (`TEXT_INPUT_MAX_BYTES`) |
| Control event (Android LAN injector) | Touch 32 B; Key 25..=29 B; Scroll 20 B; Text 12 B + 1..=4,096 B; MultiTouch variant `7` 40..=220 B (`20 + 20 × N`, `N = 1..=10`, unique pointer ids 0..=31); DeviceControl variant `8` 16 B with action `0..=5`; InputMode variant `9` 16 B with mode `0..=1`; RelativeMouse variant `10` 17 B (`dx`/`dy` i16 LE, `buttons` u8); exact length, valid action/keycode ranges, modifier mask `0x7770FF`, finite touch coordinates (non-negative) and scroll values, pressure 0..=1, strict UTF-8 |
| Audio Opus payload | 1..=8,192 bytes; 48 kHz; 1..=2 channels |
| Notification app/title/body/icon | 1..=128 / 0..=256 / 0..=4096 / 1..=65,536 bytes |
| Quick reply text | 1..=4096 bytes |
| File name | 1..=255 bytes, not `.`/`..`, no controls/`/`/`\` |
| File chunk | 1..=262,144 bytes; `offset + len` no overflow; total ≤ 16 GiB |
| ABR target | 1,000..=25,000 kbps; RTT/decode P50 ≤ 60,000,000 µs |
| Handoff ack | exactly 11 bytes, version 1, transport 0/1, `session_id ≤ i64::MAX` |
| QR pairing URI | version 1; exactly 6 unique fields; `pk` 32 B, `secret` 16 B unpadded base64url; host 1..=255; port 1..=65535; exp > 0 |
| QR pairing mode | default/max TTL 120,000/600,000 ms; max 5 failed attempts; proof 33 B, ack 1 B; single-use |
| Discovery | ≤ 16 TXT records, key ≤ 32 B, value ≤ 256 B, label ≤ 64 B, host ≤ 255 B |
| QUIC handshake / idle | handshake 10 s, channel wait 10 s, idle 30 s, keep-alive 5 s |

## 11. Conformance and golden vectors

- `crates/core/tests/crypto-vectors.json` pins X25519/HKDF/AEAD outputs, the
  6-word SAS and Android hex SAS, USB video/control/session-info frames,
  bincode payloads for `0x06`..`0x0F` and clipboard variant `5`, video
  capabilities/settings vectors (`video_capabilities_hex`,
  `video_settings_hex`), multi-touch variant `7`, QR pairing vectors
  (`qr_pairing_uri`, `qr_pairing_proof_hex`, `qr_pairing_ack_hex`), and Android
  text-input bounds (`TEXT_INPUT_MAX_BYTES = 4096`). `gen_vectors.rs` verifies
  the payloads in Rust; Android `WireVectorTest.kt`, `VideoCapabilitiesWireTest.kt`,
  `MultiTouchTest.kt`, and `QrPairingTest.kt` assert the same bytes, and the
  Swift `MultiTouchCodec.swift` codec + `MultiTouchCodecTests.swift` pin the
  same variant-7 golden vector (Rust contract test checks the literal).
- `crates/core/tests/wire-constants.json` pins numeric constants (including
  QR pairing, multi-touch, and `TEXT_INPUT_MAX_BYTES = 4096`); Rust
  `verify_wire_constants` and Android `WireConstantsTest.kt` assert them.
- `protocol/v0/capabilities.json` pins capability IDs/values; Rust
  `capability_registry.rs` checks the registry against compiled constants,
  discovery TXT names, and the generated Rust/Kotlin/Swift files, and Android
  `CapabilityRegistryTest.kt` checks the generated Kotlin constants and TXT
  behavior against the copied registry.

## 12. Scope not in v0 yet

- Automatic USB↔LAN handoff is wired into live desktop sessions (#85):
  reader loss falls back to a live LAN leg or a saved pinned endpoint, USB
  promotion failure returns to the live LAN leg, successful promotion re-keys,
  and `transport:handoff` drives UI/session audit state. Hardware verification
  remains pending.
- Android LAN video sending (#80) is wired on encrypted QUIC stream `1`, and
  desktop LAN video receive/render (#81) consumes, validates and renders those
  frames through the existing decoder/Canvas2D-or-native pipeline only after
  SAS/TOFU authorization, negotiated `CAPABILITY_VIDEO` and capability/sink
  gating; malformed, oversized, tampered, replayed and unauthenticated frames
  fail closed before render. Android LAN control receive/dispatch (#82/#96) accepts
  authorized `Touch`/`Key`/`Scroll`/`Text`/`MultiTouch` (variant 7),
  `DeviceControl` (variant 8), `InputMode` (variant 9), and `RelativeMouse`
  (variant 10) events on channel `3` behind TOFU/SAS, capability, epoch-0,
  and replay gates; desktop multi-touch gesture handlers and UI wiring (#97)
  detect touchscreen multi-pointer and trackpad ctrl+wheel pinch gestures,
  map every pointer via `map_touch_coords`, send variant-7 `MultiTouch` over
  `send_multi_touch` (LAN channel `3` when installed, USB otherwise, SAS-gated)
  and cancel all tracked pointers on touchcancel/blur/visibility loss; normal
  trackpad two-finger scroll stays `Scroll`. Desktop LAN input send (#83) routes
  touch/key/scroll/raw keycodes over authorized channel `3` (loopback-tested).
  LAN ABR feedback (#84) drives a dedicated Android LAN encoder clamped to
  1–25 Mbps and the persisted ceiling without touching the separate USB
  encoder. Dynamic orientation/rotation (#95) routes validated absolute
  quarter-turns (`0..=3`) over the active USB/LAN control path; Android applies
  the rotation through the shell-UID helper and resizes displays/encoders on
  dimension changes while desktop frame layout and touch mapping follow.
  Trusted device controls (#102) add append-only `ControlEvent`
  variant `8` and desktop `send_device_control` (screen off, stay awake on/off,
  power, volume up/down) over the same authorized control path; the session
  menu honest-disables them when `control` is false or the session is iOS
  view-only, and the Android helper logs/no-ops unsupported OEM/API paths.
  Optional physical HID mode (#104) adds `InputMode`/`RelativeMouse` variants
  `9`/`10`, desktop `send_input_mode`/`send_relative_mouse`, and a session-menu
  toggle; `/dev/uhid` support is hardware-dependent and falls back honestly to
  injected input. The CLI exposes `input device` on its existing USB-only input
  path (no CLI UHID toggle yet). Hardware
  cross-language verification remains pending; no session-pause runtime or
  `control_events` audit table exists in this tree, so pause gating and
  kind-only audit rows must be re-audited if those subsystems return.
  `get_capabilities` reports `video` only on ffmpeg builds and `control` and
  `rotate` true; `ios_control` stays off; LAN video negotiation is also gated
  on the decoder
  sink being attached. USB video parity (`0x13`/`0x14` plus sealed
  capabilities/identity) is added by #101 below.
- Ticket #100 adds the append-only `VideoCapabilities` (`0x13`) /
  `VideoSettings` (`0x14`) protocol and Android runtime foundation: runtime
  probe selects hardware H.265 only when present, prefers hardware H.264 with
  software H.264 fallback, scales output to `max_size` within probed
  dimensions/alignment, validates FPS/bitrate against reported bounds, falls
  back from a failing H.265 start to H.264 with clamped FPS/bitrate while
  emitting the actual codec, applies bitrate live via `MediaCodec` parameters
  (failing closed on rejection), and restarts/resizes the encoder surface for
  codec/resolution/FPS changes. Desktop per-device settings, persistence, and
  UI controls landed in #101.
- Ticket #101 adds desktop per-device video quality/codec controls with
  SQLite persistence in `paired_devices` (`preferred_codec`, `preferred_max_size`,
  `preferred_max_fps`, `preferred_bitrate_kbps`; old `preferred_resolution` rows
  migrate). Desktop Settings → Devices edits prefs with capability fetch and
  `session:video-capabilities`, honestly disables unsupported codecs with
  reasons, and shows validation/backend errors; the global default codec row is
  removed. Persisted prefs are negotiated/clamped on connect and applied live
  over USB (`0x14` control envelope) and LAN (stream-0 `0x14`); unauthenticated,
  unsupported, malformed, or rejected updates fail closed with the encoder
  unchanged. Android USB `SocketServer` advertises sealed capabilities/identity
  and applies gated `0x14` settings through the USB encoder only; LAN settings
  apply only to the dedicated LAN encoder. Known limits:
  Android USB identity is still the placeholder discovery fingerprint, not the
  X25519 identity key; reported capability snapshots are in-memory only; Gradle
  test/build and hardware verification for #101 remain pending; CLI video
  settings flags/commands are deferred (`docs/CLI.md`).
- iOS is a non-buildable skeleton and has no verified transport.
- Hardware cross-language verification remains pending; see
  [`PHASE_2_HARDWARE_SMOKE.md`](PHASE_2_HARDWARE_SMOKE.md).
