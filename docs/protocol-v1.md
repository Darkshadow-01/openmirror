# OpenMirror protocol v1 (Pairing, Trust, encrypted session)

This is the cross-language contract between Rust `crates/core` and the Kotlin Companion.
All byte arrays in JSON are **base64url without padding**. All multi-byte integers inside
binary envelopes are **little-endian** unless stated otherwise (nonces use big-endian via
`Nonce::from_seq_and_stream`).

## Roles and directions

- Role codes: `Host = 0`, `Companion = 1` (JSON strings `"host"`, `"companion"`).
- Direction codes / stream ids: `HostToCompanion = 1`, `CompanionToHost = 2`.
- Session keys come from `derive_session_keys(ephemeral_shared)`:
  - `d2s` (`openmirror-v1-d2s-enc`) = **Companion -> Host** (`companion_to_host`)
  - `s2d` (`openmirror-v1-s2d-enc`) = **Host -> Companion** (`host_to_companion`)

## Wire frames

Existing `wire.rs` framing stays the outer byte stream:
`[u32 LE payload_len][u8 FrameKind][payload]`, max payload 16 MiB.

`FrameKind`: `Pairing=0x01`, `Video=0x02`, `Control=0x03`, `ControlAck=0x04`,
`Heartbeat=0x05`, `Handshake=0x06`, `Capability=0x07`, `VideoFeedback=0x08`.

- `Pairing` frames carry unencrypted `PairingMessage` JSON during initial pairing.
- `Handshake` frames carry unencrypted `SessionHandshakeMessage` JSON on reconnect.
- All other frame kinds carry an encrypted envelope as their payload once a session is active.

## QR Pairing payload

JSON UTF-8 string; default TTL 120 s, maximum 300 s; token is 16 random bytes.

```json
{"version":1,"address":"192.168.1.20","port":47654,"token":"EREREREREREREREREREREQ","issued_at":1700000000,"expires_at":1700000120,"host_public_key":"_TOE4TKtAqVsePRVR-5AA43HkAK5DSntkOCO7nYq5xU"}
```

- `version`: must be `1`.
- `address`: non-empty Host LAN address string.
- `port`: non-zero u16.
- `token`: base64url of 16 bytes, one-time pairing token.
- `issued_at` / `expires_at`: Unix seconds; `expires_at > issued_at` and difference <= 300.
- `host_public_key`: base64url of the Host's 32-byte X25519 identity public key.
- Expired payloads (`now >= expires_at`) must be rejected and never pin Trust.

## Pairing handshake messages (JSON in `Pairing` frames)

Internally tagged with `"type":"hello" | "response" | "confirm"`:

```json
{"type":"hello","version":1,"role":"companion","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","token_proof":"<b64url32>","device_name":"Pixel 9"}
```

```json
{"type":"response","version":1,"role":"host","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","token_proof":"<b64url32>"}
```

```json
{"type":"confirm","version":1,"role":"companion","sas_confirmed":true,"confirm_mac":"<b64url32>"}
```

Each side generates a fresh X25519 **ephemeral** keypair per handshake and has a long-term
X25519 **identity** keypair. For QR (LAN) pairing the Host identity public key must match the QR
payload and `token_proof` is mandatory; for USB pairing `token_proof` is omitted from both
`hello` and `response`, and the Host identity is learned from `response` and pinned only after
both sides confirm the matching SAS (see USB Link).

Token proof (HMAC-SHA256, key = 16-byte token, 32-byte tag):

```
msg = "openmirror-v1-token-proof"
    || role_code(1B)
    || identity_public_key(32B)
    || ephemeral_public_key(32B)
```

Companion sends `Hello` with its keys/proof; Host checks token and freshness, replies `Response`
with its keys/proof. Companion checks the Host identity key equals the QR key and the Host proof.

Key material:

- Ephemeral shared secret: `X25519(own ephemeral private, peer ephemeral public)`.
  Session keys: `derive_session_keys(ephemeral_shared)` as above.
- Static identity shared secret: `X25519(own identity private, peer identity public)`.
  Used only as the HMAC key for confirmation.
- Transcript hash (SHA-256, 32 bytes), host keys first:

```
transcript = SHA256(
  "openmirror-v1-pairing-transcript"
  || host_identity(32B) || host_ephemeral(32B)
  || companion_identity(32B) || companion_ephemeral(32B)
)
```

- SAS: `compute_combined_fingerprint(host_identity, companion_identity)` (sorted keys), then the
  existing 6-word SAS mapping. For compact UI, the 6-digit SAS is the big-endian u32 of the
  first 4 fingerprint bytes modulo 1,000,000, zero-padded (`000000`..`999999`). Pinned key
  identity is the peer's identity key.
- Confirm MAC (HMAC-SHA256, key = static identity shared secret):

```
msg = "openmirror-v1-confirm"
    || transcript(32B)
    || role_code(1B)
    || 0x01
```

Both sides must explicitly confirm the matching SAS (`confirm` frame with `sas_confirmed=true`)
before Trust is pinned. Failed, cancelled, or expired pairing pins no Trust.

## USB Link (AOA)

USB Link uses Android Open Accessory (AOA) mode and carries the **same** length-prefixed wire
frames as LAN TCP: `Pairing`, `Handshake`, `Capability`, encrypted `Video`, `Control`,
`ControlAck`, and `Heartbeat`. Only the byte transport changes (AOA accessory bulk IN/OUT
endpoints). When AOA is unavailable, the ADB fallback carries the exact same wire frames over a
TCP loopback connection reached through `adb reverse` (see ADB Link below). There is no separate
USB session protocol.

### Mode switch (Host -> Android phone)

The Host enumerates USB devices and probes known Android vendor IDs plus Google
(`0x18d1`) with the AOA control requests (`bmRequestType` vendor/device, `wIndex=0`):

| Request | Code | Direction | `wValue` | Data |
| --- | --- | --- | --- | --- |
| `GET_PROTOCOL_VERSION` | `0x33` | IN | 0 | 2 bytes LE protocol version (must be >= 1) |
| `SEND_STRING` | `0x34` | OUT | string id `0..5` | UTF-8 string with trailing NUL |
| `START_ACCESSORY` | `0x35` | OUT | 0 | none |

The six strings are `0: "OpenMirror"`, `1: "OpenMirror Host"`, `2: "OpenMirror USB Link"`,
`3: "1"`, `4: ""`, `5: ""`. After `START_ACCESSORY` the phone disconnects and re-enumerates
as an AOA accessory with vendor ID `0x18d1` and product ID `0x2d00`..`0x2d05`; the Host claims
interface 0 and selects its first bulk OUT/IN endpoint pair.

### Companion declaration and attach behavior

The Companion declares `<uses-feature android:name="android.hardware.usb.accessory">` and an
`android.hardware.usb.action.USB_ACCESSORY_ATTACHED` intent filter with
`res/xml/accessory_filter.xml` matching manufacturer `OpenMirror`, model `OpenMirror Host`,
version `1`. When attached, the filtered activity opens the accessory `ParcelFileDescriptor`
(after USB permission if needed) and either:

- reconnects automatically if a trusted USB peer exists (Trust record with `endpoint = null`),
  using the existing `Handshake` exchange over the new bulk link, or
- starts USB pairing: `PairingMessage.Hello` with **no** `token_proof`, receives `Response` with
  no `token_proof`, displays the 6-digit/6-word SAS, and pins Trust only after both sides confirm.

The Host accepts tokenless `PairingHello` **only** on a USB link and uses SAS-gated USB pairing
with no QR payload/expiry; a token-proof Hello is rejected on USB, and a tokenless Hello is
rejected on LAN. USB pairing stores the Companion's trusted Host with `endpoint = null` (there
is no LAN address to save). Host and Companion confirm the same SAS before pinning Trust, then
the Host sends the encrypted `Capability` frame exactly as on LAN.

On unplug the USB link closes: the Host returns to reconnecting state and the Companion keeps
Trust and returns to its pairing screen. Re-attaching the accessory triggers the automatic
reconnect above; no QR or token is involved, and fresh ephemeral keys reset session keys and
sequence spaces. See `docs/usb-link.md` for Linux udev, Windows WinUSB/Zadig, LAN fallback, and
manual hardware verification steps.

## USB Link (ADB fallback)

ADB Link is the optional USB fallback for phones with USB debugging enabled and does not change
the protocol or crypto. The Host runs the `adb` CLI with argument arrays (no shell strings):

1. `adb devices -l` to find an online (`device`) phone; unauthorized/offline states are reported
   visibly and never launch the Companion.
2. `adb -s <serial> reverse tcp:<host_port> tcp:<host_port>` so the Companion can dial the Host's
   existing TCP listener on `127.0.0.1:<host_port>`. The reverse mapping is removed and re-added
   before every launch attempt, including retries and reconnects.
3. `adb -s <serial> shell am start -n com.openmirror.app/.MainActivity --es openmirror.adb.port <port> --es openmirror.pairing_payload <json>`
   to foreground the Companion and hand it the Host's current one-time QR `PairingPayload`.
   The JSON is single-quoted for the remote `adb shell`, not concatenated into a local shell.

The Companion reads `openmirror.adb.port` and optional `openmirror.pairing_payload` on launch or
`onNewIntent`. On first contact it validates the payload expiry, connects to
`127.0.0.1:<port>`, and runs the normal token-gated `Pairing` handshake (`Hello`/`Response`/
`Confirm`) with the matching 6-digit SAS; Trust is pinned only after both sides confirm and the
encrypted `Capability` frame arrives. On later launches a trusted Host matching the payload's
`host_public_key` (or the most recent trusted Host when no payload is supplied) reconnects with
the normal `Handshake` exchange without using the one-time token, even if the payload has expired.
A paired Companion keeps its LAN endpoint if one was in the payload. Failed/expired first
contact pins no Trust. On link drop the Host returns to reconnecting, re-runs reverse, and
re-launches the Companion; credentials/keys and sequence spaces reset per fresh session as on
AOA and LAN. See `docs/adb-link.md` for manual verification and limitations.

## Trust store

`TrustStore` records hold only `public_key` (peer identity public key), `name`, optional
`endpoint {address, port}`, and `paired_at` Unix seconds. Never store private keys.

`FileTrustStore` JSON:

```json
{"version":1,"peers":[{"public_key":"<b64url32>","name":"Pixel 9","endpoint":{"address":"192.168.1.44","port":47654},"paired_at":1700000000}]}
```

Writes are atomic (temp file + rename) with mode `0600` on Unix.

## Encrypted session envelope

For a session frame, the outer `Frame.kind` stays the real kind (`Video`, `Control`, ...).
The outer payload is:

```
[8B seq LE][ciphertext data][16B Poly1305 tag]
```

- `seq` starts at 1 and increments by 1 for each sent frame in that direction.
- Nonce (12B) = `Nonce::from_seq_and_stream(seq, direction_stream_id)`:
  `seq.to_be_bytes()[8] || stream_id.to_be_bytes()[4]`.
- Key = `d2s` for Companion->Host, `s2d` for Host->Companion.
- AAD = `"openmirror-v1-frame" || frame_kind_byte || direction_code || seq.to_le_bytes()[8]`.
- Receiver decrypts with the incoming direction, then applies the monotonic replay guard keyed
  by `(epoch=0, stream_id=direction)`. Replayed/rolled-back frames are rejected. Only update the
  guard after authenticated decryption succeeds.
- Plaintext max size = `16 MiB - 8 - 16` bytes; shorter than `8 + 16` is malformed.

## Reconnect handshake (JSON in `Handshake` frames)

No QR/token is used; both identity keys must already be pinned. Same fresh ephemeral exchange,
but transcript domain is `"openmirror-v1-session-transcript"` and confirm MAC message is the same
`"openmirror-v1-confirm"` construction with that transcript. Messages:

```json
{"type":"hello","version":1,"role":"companion","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","device_name":"Pixel 9"}
{"type":"response","version":1,"role":"host","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>"}
{"type":"confirm","version":1,"role":"host","key_confirmation":"<b64url32>"}
```

`device_name` is optional in both pairing and reconnect `hello` messages. When present and
non-empty, the Host uses it as the peer name in the Mirror View title and Trust record; older
peers that omit it fall back to the saved/default name.

Responder rejects a `hello` whose identity key is not in its Trust store. Initiator rejects a
`response` whose identity key differs from the pinned peer. Both exchange confirm MACs; only
then are session keys usable. Each reconnect has fresh ephemeral keys, so session keys and
sequence spaces reset safely without reusing AES/ChaCha nonces.

## Session state machine

`Disconnected -> Pairing -> Connected` (or back to `Disconnected` on failure),
`Disconnected -> Connecting -> Connected`, `Connected -> Reconnecting -> Connecting`,
and `connect_failed` goes to `Reconnecting` when a peer is known else `Disconnected`.
`can_send_control()` is true only in `Connected`. Connecting/reconnecting requires the peer key
to exist in the Trust store.

## Video capability handshake

After a session becomes `Connected` (either the final pairing confirms or the reconnect confirm
completes), the Host immediately sends an encrypted `FrameKind::Capability` frame. Its plaintext
payload is JSON UTF-8:

```json
{"type":"video_capability","version":1,"codecs":["h264"],"profiles":["baseline","main"]}
```

- `codecs` lists `"h264"`; `profiles` lists the H.264 profiles the Host can decode
  (`"baseline"` and `"main"`).
- `version` must be `1`; both `codecs` and `profiles` must be non-empty.
- The Companion waits for this frame before entering `Connected`, pinning Trust, starting screen
  capture, or sending any `Video` frames. If the frame is missing, malformed, or does not offer
  H.264 baseline/main, the Companion fails the connection and shows an error/retry state.
- The Host never sends video; the capability frame uses the same encrypted envelope as all other
  session frames and consumes Host->Companion sequence number `1` on a new session.

## Video frames (H.264)

`FrameKind::Video` plaintext payloads carry a compact binary packet:

```
offset  size  field
0       1     version          = 1
1       1     packet_type      1 = Config, 2 = Frame
2       1     flags            bit 0 = keyframe; all other bits MUST be 0
3       1     rotation         display rotation quarter turns from natural orientation, 0..=3
4       2     width            encoded luma width, u16 LE, non-zero
6       2     height           encoded luma height, u16 LE, non-zero
8       4     sequence         frame sequence, u32 LE (Config uses 0)
12      8     timestamp_us     capture timestamp in microseconds, u64 LE
20      4     payload_len      payload byte length, u32 LE
24      ...   payload          Annex-B H.264 bytes (SPS/PPS or one access unit)
```

All multi-byte integers are little-endian. `payload_len` must equal the remaining payload
length exactly; unknown types, non-zero flag bits, rotation > 3, zero dimensions, and truncated
headers are malformed.

`rotation` is the Android display rotation as clockwise quarter turns from the device's
natural orientation (`Surface.ROTATION_0..ROTATION_270` -> `0..3`). `width`/`height` are the
encoded luma dimensions **already in that current display orientation** (they swap between
portrait and landscape), so the decoded frame is upright and the Host does not rotate pixels
again. `rotation` and `width`/`height` together identify a display geometry change; the Host
clears any stale frame at the old geometry and re-fits the Mirror View to the new frame
dimensions.

- **Config** (`packet_type=1`): Annex-B SPS and PPS (`00 00 00 01` or `00 00 01` start codes),
  emitted before the first frame and whenever the encoder output format changes, including every
  rotation/resize reconfigure (Android `csd-0` + `csd-1`). `flags` bit 0 is 0.
  `sequence`/`timestamp_us` are informational.
- **Rotation reconfigure**: on a display rotation/size change the Companion restarts the
  MediaCodec encoder and virtual display at the new `captureGeometry` (swapped encode dimensions
  when needed), continues the frame `sequence`, emits the new Config SPS/PPS carrying the new
  `rotation`/`width`/`height`, requests a sync frame, and the next Frame is a keyframe with the
  same new metadata. No frame from the old encoder is allowed to interleave after the new Config.
- **Frame** (`packet_type=2`): one encoded H.264 access unit in Annex-B form. The first frame
  after Config is an IDR keyframe (`flags` bit 0 set). Android MediaCodec output is normalized
  from start-code or AVCC 4-byte length-prefixed NALs into Annex-B; no B-frames are emitted
  (Constrained Baseline, ~720p short side, device aspect, 30 fps, ~2 Mbps, 1 s I-frame interval).
- The packet itself is carried as the plaintext of an encrypted `FrameKind::Video` frame; outer
  wire framing and the encrypted envelope are unchanged.

### Host decode and rendering behavior

- The Host decodes H.264 behind a `VideoDecoder` seam: hardware VA-API (Linux), Media Foundation
  (Windows), or VideoToolbox (macOS), with automatic fallback to the pure-Rust `rusty_h264`
  software decoder on probe/init, configure, or decode failure. Backend selection, logging, and
  platform status are documented in `docs/decoding.md`. Decode supports H.264 baseline/main streams.
- A Config packet resets the decoder and installs SPS/PPS. The Host only produces frames for
  complete access units; frames before a keyframe or malformed H.264 packets are counted/ignored
  without dropping the session or crashing.
- Newest-frame backpressure: only one undecoded packet and one decoded frame are retained. If
  frames arrive faster than they can be decoded, stale pending frames are overwritten, counted,
  and only the newest complete frame is uploaded/rendered.
- The Mirror View renders the newest decoded RGBA frame edge-to-edge with aspect-fit
  letterboxing/pillarboxing (never stretched) using the frame's `width`/`height`, and input
  mapping maps through the same fitted rect so touch/scroll stay proportional after rotation.
  On a Config or Frame geometry change (`width`, `height`, or `rotation`), the Host clears the
  stale current frame before the new keyframe decodes, so an old-aspect frame is never shown.
  On disconnect, session failure, or reconnect, the last frame and GPU texture are cleared
  immediately and control remains gated.
- Screen audio is not part of this video path; control input uses the encrypted `Control` frames
  described below.

## Video feedback (adaptive bitrate)

`FrameKind::VideoFeedback` (`0x08`) is an encrypted **Host -> Companion** frame. Its plaintext
payload is a fixed 12-byte little-endian binary packet:

```
offset  size  field
0       1     version          = 1
1       1     pressure         0 = healthy, 1 = backpressure/loss observed
2       2     reserved         must be 0
4       4     dropped_frames   u32 LE stale undecoded frames overwritten since last feedback
8       4     decode_errors    u32 LE decode/config failures since last feedback
```

Unknown version, non-zero reserved bytes, `pressure` outside `0..=1`, or any length other than
12 is malformed. It consumes the normal Host->Companion encrypted sequence number and replay
guard; the Companion opens every session frame so gaps/replays are still detected.

- **Host emission**: feedback is emitted immediately when stale frames were dropped or decode
  errors occurred since the previous feedback, and otherwise at most once per second while video
  is active (healthy `pressure=0`, zero counters). There is no unbounded queue: feedback is a
  single best-effort frame and stats only track deltas since the last sent feedback.
- **Companion AIMD**: pressure means `pressure || dropped_frames > 0 || decode_errors > 0`.
  Bounds are start `2_000_000` bps, minimum `400_000` bps, maximum `6_000_000` bps. On pressure
  the bitrate becomes `max(min, floor(current * 3 / 4))` and requests a sync frame; on healthy
  feedback it becomes `min(max, current + 200_000)`. The controller applies the new bitrate with
  `MediaCodec.PARAMETER_KEY_VIDEO_BITRATE` and requests a keyframe with
  `PARAMETER_KEY_REQUEST_SYNC_FRAME` when practical. The same pure AIMD decision logic exists in
  both `crates/core/src/video.rs` (`AdaptiveBitrateController`) and Kotlin
  `VideoEncoding.kt` (`AdaptiveBitrateController`).

Shared cross-language fixtures for the capability JSON, Config/Frame packets, and
`video.feedback_packet` live in `crates/core/tests/protocol-fixtures.json` under `video`, checked
by both `crates/core/tests/protocol_fixtures.rs` and Kotlin `ProtocolFixturesTest`.


## Control frames

`FrameKind::Control` carries an encrypted plaintext payload: the `ControlEvent` enum encoded with
Rust `bincode` 1.3 defaults (little-endian integers, `u32` variant tags, `f32` IEEE-754 LE, and
UTF-8 `char` / `Option<char>` tag `0` or `1`). Kotlin `encodeControl`/`decodeControl` in
`Wire.kt` must stay byte-for-byte compatible. Shared vectors live in
`crates/core/tests/protocol-fixtures.json` under `control_events`.

| Tag | Variant | Payload fields |
| --- | --- | --- |
| 0 | `Touch` | `pointer_id: i32`, `action: u32` (`Down=0, Up=1, Move=2, Cancel=3`), `x: f32`, `y: f32` |
| 1 | `Key` | `keycode: u32`, `action: u32` (`Down=0, Up=1`), `character: Option<char>`, `modifiers: u32` |
| 2 | `Scroll` | `x: f32`, `y: f32`, `dx: f32`, `dy: f32` |
| 3 | `Nav` | `action: u32` (`Home=0, Back=1, Recents=2, Notifications=3, QuickSettings=4, Lock=5`) |
| 4 | `Rotate` | `degrees: u16` |
| 5 | `VolumeUp` | none |
| 6 | `VolumeDown` | none |

Semantics:

- **Touch** `x`/`y` are normalized `0.0..=1.0` device coordinates in the current display
  orientation. The Host maps Mirror View points through the aspect-fit video rect, ignoring
  letterbox/pillarbox bars and clamping drag/up points that leave the fitted frame. `Cancel` (and
  session teardown) must release any active touch; the Host tracks the active pointer and sends a
  best-effort `Touch(Cancel)` at the last position before failing a still-writable link, and clears
  it on disconnect.
- **Scroll** `x`/`y` are the normalized pointer position; `dx`/`dy` are normalized finger-drag
  deltas relative to the device dimensions (positive `dx` = finger moves right, positive `dy` =
  finger moves down; this scrolls content left/up). The Host maps wheel/trackpad deltas directly
  into `dx`/`dy`; the Companion injects a short swipe gesture.
- **Key** `keycode` is an Android `KeyEvent.KEYCODE_*` value (`0` when not representable),
  `character` is one Unicode scalar for text input, and `modifiers` is a bitmask:
  `Shift=1`, `Ctrl=2`, `Alt=4`, `Meta=8`. Printable text is sent as `Down` + `Up` with
  `character=Some(ch)`; non-text keys (Enter, Backspace, Delete, Tab, arrows, Home/End/Page keys)
  use their Android keycode.
- **Nav** maps to Android global actions (Home, Back, Recents, Notifications, Quick Settings,
  Lock). `Lock` requires Android 9+; `QuickSettings` uses the global action on Android 12+ and
  falls back to a top-edge shade swipe on older versions.
- **Rotate** is clockwise degrees; Android Accessibility exposes no API to force another app's
  orientation, so the Companion treats it as best-effort/no-op and rotation follows device
  auto-rotate.
- **VolumeUp/VolumeDown** adjust the Android media stream.
- Control is accepted only on a trusted, `Connected` encrypted session. Host rejects control in
  Disconnected/Pairing/Connecting/Reconnecting; Companion injects only decrypted `Control` frames
  from its active trusted session and cancels any active injected gesture on `endSession`,
  failure, or shutdown.
