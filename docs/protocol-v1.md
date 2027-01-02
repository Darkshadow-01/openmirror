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
`Heartbeat=0x05`, `Handshake=0x06`, `Capability=0x07`, `VideoFeedback=0x08`,
`TrustRevoke=0x09`, `Notification=0x0A`.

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
- Any all-zero X25519 shared secret (a low-order peer public key) is rejected during key
  agreement; both ephemeral and static agreement fail closed and derive no session keys or
  confirmation MAC.
- Transcript hash (SHA-256, 32 bytes), host keys first:

```
transcript = SHA256(
  "openmirror-v1-pairing-transcript"
  || host_identity(32B) || host_ephemeral(32B)
  || companion_identity(32B) || companion_ephemeral(32B)
  || companion_device_name(UTF-8 bytes, empty if omitted)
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
before Trust is pinned. Failed, cancelled, or expired pairing pins no Trust. The Host rejects
expired Pairing `hello`/`confirm` messages and `confirm_sas` after the payload expiry; the
Companion also re-validates payload expiry before sending its SAS confirm, so an offer that
expires while the SAS screen is open fails without pinning Trust.

## USB Link (AOA)

USB Link uses Android Open Accessory (AOA) mode and carries the **same** length-prefixed wire
frames as LAN TCP: `Pairing`, `Handshake`, `Capability`, encrypted `Video`, `Control`,
`ControlAck`, `Heartbeat`, `VideoFeedback`, `TrustRevoke`, and `Notification`. Only the byte stream changes (AOA
accessory bulk IN/OUT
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

- reconnects automatically if a trusted peer exists (including a LAN-paired peer with a stored
  endpoint, which is preserved for fallback), using the existing `Handshake` exchange over the
  new bulk link, or
- starts USB pairing: `PairingMessage.Hello` with **no** `token_proof`, receives `Response` with
  no `token_proof`, displays the 6-digit/6-word SAS, and pins Trust only after both sides confirm.

The Host accepts tokenless `PairingHello` **only** on a USB link and uses SAS-gated USB pairing
with no QR payload/expiry; a token-proof Hello is rejected on USB, and a tokenless Hello is
rejected on LAN. USB pairing stores the Companion's trusted Host with `endpoint = null` (there
is no LAN address to save). Host and Companion confirm the same SAS before pinning Trust, then
the Host sends the encrypted `Capability` frame exactly as on LAN.

On unplug the USB link closes: the Host clears the mirror and returns to reconnecting state;
the Companion stops capture/control, keeps Trust, and returns to its pairing screen. If the
trusted Host has a stored LAN endpoint the Companion schedules a backoff-bounded LAN fallback;
otherwise it waits for the accessory to re-attach. Re-attaching triggers the automatic reconnect
above (fresh ephemeral keys reset session keys and replay state; see Resilience below). The
Companion never switches from an active LAN Link to USB; LAN always wins when discovered. See
`docs/usb-link.md` for Linux udev, Windows WinUSB/Zadig, LAN fallback, and manual hardware
verification steps.

## USB Link (ADB fallback)

ADB Link is the optional USB fallback for phones with USB debugging enabled and does not change
the protocol or crypto. The Host runs the `adb` CLI with argument arrays (no shell strings):

1. `adb devices -l` to find an online (`device`) phone; unauthorized/offline states are reported
   visibly and never launch the Companion.
2. `adb -s <serial> reverse tcp:<host_port> tcp:<host_port>` so the Companion can dial the Host's
   existing TCP listener on `127.0.0.1:<host_port>`. The reverse mapping is removed and re-added
   before every launch attempt, including retries and reconnects. A reverse setup failure is shown
   as `ReverseFailed` and schedules the same bounded launch retry backoff (2 s, 4 s, ... capped at
   10 s with 0..=20% jitter), not the 1 s device scan interval.
3. `adb -s <serial> shell am start -n com.openmirror.app/.MainActivity --es openmirror.adb.port <port> --es openmirror.pairing_payload <json>`
   to foreground the Companion and hand it the Host's current one-time QR `PairingPayload`.
   The JSON is single-quoted for the remote `adb shell`, not concatenated into a local shell.

The Companion reads `openmirror.adb.port` and optional `openmirror.pairing_payload` on launch or
`onNewIntent`. On first contact it validates the payload expiry, connects to
`127.0.0.1:<port>`, and runs the normal token-gated `Pairing` handshake (`Hello`/`Response`/
`Confirm`) with the matching 6-digit SAS; Trust is pinned only after both sides confirm and the
encrypted `Capability` frame arrives. On later launches a trusted Host matching the payload's
`host_public_key` (or the most recent trusted Host when no payload is supplied) reconnects with
the normal `Handshake` exchange without using the one-time token, even if the payload has
expired. If a payload is supplied but malformed or undecodable, the Companion fails explicitly
without connecting or falling back to another trusted Host; only an absent payload selects the
most recent trusted Host.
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

Writes are atomic (temp file + rename) with mode `0600` on Unix. Both the Rust Host and Android
Companion create/restrict the temporary file to the owner before writing any trust data, so a
stale temp file with broad permissions cannot expose new Trust records or make the final file
world-readable. Both stores reject malformed or unsupported-version Trust files instead of
treating them as empty, so a corrupt file is never silently overwritten with fewer pins. Host
propagates Trust write failures (including device-name updates during reconnect) instead of
diverging in-memory state from the persisted Trust file.

## Host discovery (mDNS)

The Host advertises `_openmirror._tcp.local.` via DNS-SD with TXT properties `version=1`,
`protocol=v1`, `identity=<b64url32 Host identity public key>`, `address=<LAN address>`, and
`port=<port>`. The Companion parses `identity` as a base64url 32-byte public key and only
auto-reconnects a `TrustedPeer` whose pinned public key equals the advertised identity; mismatched
or untrusted identities are ignored. Legacy advertisements without `identity` are only accepted
when exactly one LAN-paired trusted Host exists; when multiple Hosts are trusted, generic ads are
skipped rather than guessing the most recent peer. A lost DNS-SD service clears its seen/resolved
state so rediscovery can resolve and emit it again (including a changed endpoint or identity).

## Encrypted session envelope

For a session frame, the outer `Frame.kind` stays the real kind (`Video`, `Control`, ...).
The outer payload is:

```
[8B seq LE][ciphertext data][16B Poly1305 tag]
```

- `seq` starts at 1 and increments by 1 for each sent frame in that direction. `seq = 0` is never
  valid and is rejected even on a fresh session.
- Nonce (12B) = `Nonce::from_seq_and_stream(seq, direction_stream_id)`:
  `seq.to_be_bytes()[8] || stream_id.to_be_bytes()[4]`.
- Key = `d2s` for Companion->Host, `s2d` for Host->Companion.
- AAD = `"openmirror-v1-frame" || frame_kind_byte || direction_code || seq.to_le_bytes()[8]`.
- Receiver decrypts with the incoming direction, then applies the monotonic replay guard keyed
  by `(epoch=0, stream_id=direction)`. `seq = 0`, duplicates, and any `seq` at or below the last
  accepted value are rejected. Only update the guard after authenticated decryption succeeds.
- Plaintext max size = `16 MiB - 8 - 16` bytes; shorter than `8 + 16` is malformed.

## Reconnect handshake (JSON in `Handshake` frames)

No QR/token is used; both identity keys must already be pinned. Same fresh ephemeral exchange,
but transcript domain is `"openmirror-v1-session-transcript"` and the transcript also appends the
`hello` `device_name` (UTF-8 bytes, empty if omitted); confirm MAC message is the same
`"openmirror-v1-confirm"` construction with that transcript. Messages:

```json
{"type":"hello","version":1,"role":"companion","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>","device_name":"Pixel 9"}
{"type":"response","version":1,"role":"host","identity_public_key":"<b64url32>","ephemeral_public_key":"<b64url32>"}
{"type":"confirm","version":1,"role":"host","key_confirmation":"<b64url32>"}
```

`device_name` is optional in both pairing and reconnect `hello` messages. When present and
non-empty, the Host uses it as the peer name in the Mirror View title and Trust record; older
peers that omit it fall back to the saved/default name. It is bound into the handshake transcript
(and therefore both confirm MACs), so modifying or dropping it in transit fails SAS/key
confirmation instead of relabeling the peer. For reconnect, the Host persists the updated name
only after verifying the peer's `confirm` MAC: an unauthenticated or tampered handshake leaves
the previously saved Trust record and name unchanged, and a Trust write failure reports an error,
keeps the old record, and does not connect.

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

## Resilience: reconnect backoff, Link manager, Forget, Pairing retry

### Reconnect backoff

- Both Host and Companion use bounded exponential backoff starting at 500 ms, doubling per
  failed attempt, capped at 30 s, with 0..=20% jitter and the final delay also capped at 30 s.
  Delays are kept in milliseconds end-to-end (the Host snapshot exposes `retry_in_ms`; UI formats
  sub-second waits in ms) so the initial 500 ms is not rounded up to a whole second. Backoff
  state resets after a successful trusted handshake or pairing.
- Host schedules backoff when a `Connected`/`Connecting`/`Reconnecting` session drops or fails,
  exposes the next retry delay in its snapshot, and gates outgoing USB/ADB connection attempts
  while a retry wait is active. End session and Forget Trust clear the retry schedule and pause
  outgoing USB/ADB scans until a new user action (Refresh QR, Connect with USB, or a successful
  session/pairing); LAN acceptance still lets a trusted Companion reconnect explicitly. A Host
  Reconnect action for a trusted phone resets backoff, resumes outgoing USB/ADB attempts and
  enters Reconnecting to wait for the pinned Companion to dial in; the Host never claims to
  outbound-dial a LAN phone itself, and accepts only the pinned peer's reconnect Hello while
  rejecting unrelated trusted peers without disturbing the selected reconnect state.
- Companion schedules the next automatic reconnect after a dropped trusted LAN session or a
  failed automatic attempt, and ignores network/lifecycle triggers until the delay elapses.
  End session and Forget Trust cancel any pending timer and reset backoff; after End a later
  explicit/lifecycle reconnect starts a fresh initial-delay attempt. Forget deletes the pin so no
  automatic reconnect can find the peer. The Companion Failed screen also offers direct
  Reconnect for trusted Hosts (clearing backoff) in addition to Try again and Forget desktop.
- Failed/tampered/expired Pairing offers pin nothing and leave the Companion in `Failed`/
  retryable state; Host rotates the QR on pairing failure/expiry. Retry with a fresh Link (and
  fresh QR if expired) stores no remnants of the failed offer.

### Link manager and stream isolation

Preference order for the same trusted device is **LAN -> AOA USB -> ADB loopback**. A candidate
replaces the active Link only when strictly preferred; equal/lower candidates are rejected and
dropped so two Links never feed one Mirror Session. During a switch the old Link is closed, any
active touch gets a best-effort `Cancel`, and the old encrypted session, video decoder/frame,
control state, and replay guard are discarded before a fresh handshake with fresh ephemeral keys
on the new Link. Late frames from the old session fail authentication/replay checks on the new
session and cannot reach video or control.

Host always accepts a LAN candidate while USB is active (switching to LAN); it scans AOA only
when no Link is attached, and prefers AOA before starting the ADB fallback (after an AOA probe
attempt it briefly holds ADB so AOA can win). Companion treats both AOA and ADB launches as USB
Links (including ADB's loopback TCP connection), so LAN discovery preempts either active USB
session with a fresh LAN handshake only when the discovered Host identity matches (or is
unambiguously the sole trusted Host). It rejects USB candidates while LAN (or any session) is
active, preserves the stored LAN endpoint for fallback, and never picks a different trusted Host
from an unrelated or legacy discovery advertisement.

### Reconnecting state and MediaProjection consent

During Reconnecting the Host clears its last decoded frame, GPU texture, active touch, and
encrypted session, and refuses control until a new encrypted session is `Connected`. The
Companion stops capture (`VideoCaptureControl.stop`), cancels any active injected gesture, drops
video-ready/encrypted/link references, and ignores video send/control frames until the fresh
session completes; old control-loop threads are gated on the exact link/session identity.

On Android, `MediaProjection` requires user consent for each capture session, and the Companion
stops capture when entering Reconnecting. When the trusted session reconnects the Companion
calls `VideoCaptureControl.start`, which requests the system projection consent again when no
capture is active; video cannot silently resume if the user denies/ignores the prompt. Control
may reconnect, but mirroring resumes only after consent; denial fails capture cleanly, keeps
Trust, and lets the user retry.

### Forget Trust

Forgetting a trusted peer persists removal of its pinned identity key and stored endpoint from
the local Trust store first (atomically `0600` file on desktop/Android; memory changes only after
the write/rename succeeds). Only then does it close the Link, cancel retries/capture/control,
clear stale video/control, update the UI, and prevent automatic reconnect because the peer key is
no longer trusted. Incoming reconnect `hello` from that key is rejected. If the local save fails,
the Trust pin and active session stay intact, the failure is surfaced honestly to the UI, and no
revoke is sent.

When the peer is a `Connected` trusted session, after local persistence succeeds the forgetting
side sends an encrypted `TrustRevoke` frame (`FrameKind::TrustRevoke = 0x09`) whose plaintext
payload is the one-byte `TRUST_REVOKE_VERSION = 1` (`[0x01]`). The receiving side validates the
version, persists removal of the peer's Trust pin and stored endpoint, cancels
retries/capture/control, tears down the session, updates its UI, and rejects future reconnect
attempts from that key. A malformed or unsupported `TrustRevoke` payload is rejected as a
protocol failure without removing Trust. If persisting the received revoke fails, the receiving
side still tears down capture/control/session and surfaces an error rather than leaving a stale
Connected session; the local pin remains until a later local Forget succeeds. Delivery is best
effort: if the Link is down or the peer is offline, the frame cannot be sent and local Forget
still completes; the other side must Forget locally (or stop retrying) to remove its copy of the
pin.

### Resilience tests and manual smoke steps

Headless Rust tests cover bounded backoff/reset/stop, LAN/AOA/ADB preference with Host/Link
switchover and stream isolation, stale replay rejection, reconnect video/control clearing,
keyframe enforcement and reverse-setup backoff, Host Forget Trust persistence/encrypted
revocation/invalid-payload rejection, and Pairing retry. Shared Rust/Kotlin fixture tests cover
pairing/session agreement plus tampered token/confirm/MAC, device-name and ciphertext rejection,
replay and rollback rejection, expiry boundaries, and failed Pairing/confirm flows pinning no
Trust. Kotlin JVM tests cover Companion backoff/reset/stop, link-loss capture/injection teardown,
fresh-key/replay reset on reconnect, LAN-over-USB policy and USB->LAN fallback, Forget
revoke/receipt/no auto-reconnect, rotation decisions, Trust file corruption failure, and Pairing
retry including expiry before SAS confirm.

Audit limitations: Host persists pairing Trust before sending encrypted `Capability` and rolls
back if that send fails, but if delivery is ambiguous the Host can retain a pin while the
Companion fails before pinning; either side can Forget locally to clear the other. `TrustRevoke`
delivery remains best effort while offline. Trust writes fsync the temp file before atomic rename
but do not fsync the parent directory, so a sudden power loss after a successful return is not
covered by hardware crash testing. Manual physical-device smoke (scan QR, cancel/expire, reconnect,
forget/revoke, LAN/USB switch) still requires hardware not available in CI.

Transport security audit coverage (protocol-v1 and ADR 0002):

- Confirmed defects fixed without new crypto primitives: both replay guards accepted `seq = 0`
  on a fresh stream, the Companion control loop skipped unopened non-Control frame kinds instead
  of authenticating every session frame first, and X25519 agreement accepted all-zero low-order
  shared secrets.
- Shared fixtures (`protocol-fixtures.json`, `crypto-vectors.json`) are checked by both Rust
  and Kotlin for tamper, wrong frame kind/AAD, wrong direction, replay/rollback, an authenticated
  `seq = 0` envelope rejected on a fresh session, and an all-zero X25519 shared secret rejected.
- Session and loopback tests cover pairing and reconnect handshake boundaries, low-order X25519
  peer keys, full encrypted Video/Control/VideoFeedback/TrustRevoke/Notification round trips,
  Notification validation/replay/tamper/expiry/dismissal, fresh keys on reconnect, and rejection
  of tampered or replayed frames.
- Host Link tests record encoded wire bytes across LAN, AOA, and ADB paths and assert that
  Control, Video, and Capability plaintext never appears; real TCP loopback covers pairing plus
  encrypted Control, Video, VideoFeedback, and Notification traffic.
- Physical LAN/AOA/ADB transport behavior remains a manual smoke check on hardware; CI exercises
  loopback and in-memory Link seams only.

Manual smoke steps (physical Android phone + desktop):

1. Pair over LAN, start mirroring/control, then disable Wi-Fi (or sleep/wake the phone):
   confirm Host clears the mirror and gates control, Companion stops capture/injection, and both
   retry with increasing delays capped at 30 s. Re-enable Wi-Fi; confirm a fresh trusted
   handshake reconnects with no QR/SAS prompt. On Android accept the system MediaProjection
   prompt if it appears; denying it leaves mirroring stopped but Trust intact.
2. While connected over USB (AOA or ADB), join the same LAN / let mDNS discover the desktop:
   confirm the Host/Companion tear down the USB session and reconnect on LAN with fresh keys;
   reconnect control/video work and no stale frame appears. Unplug USB while on LAN: session
   drops cleanly as above.
3. Connect via USB while LAN is unavailable/reserved for a LAN-paired trusted Host: confirm USB
   fallback works without a new SAS/QR; unplug USB and confirm it falls back to the stored LAN
   endpoint with backoff.
4. Press End session on Host (top bar) or Companion: confirm retries stop and mirror/capture/
   control stop; on Host outgoing USB/ADB scans pause until Refresh QR/Connect with USB.
5. While connected, press Forget on Host (pairing card or top bar) or Companion (Trusted
   desktops): confirm the encrypted `TrustRevoke` removes the other side's Trust pin/endpoint,
   both sessions close, retries/capture/control stop, UI returns to pairing/disconnected, and
   neither side auto-reconnects; a manual reconnect attempt is rejected until paired again.
   Repeat with the other device offline: confirm local Forget still works and forget locally on
   the offline side as well.
6. Let a QR expire or reject/tamper a Pairing confirm: confirm no Trust file entry is written and
   the UI offers retry; retry with the fresh QR/valid confirm succeeds and pins once.
7. Send two Mirror Notifications while connected (using the Companion forwarding once available or
   a protocol test peer): confirm both appear stacked in the top-right of the Mirror View, stay
   clear of the Floating Capsule, auto-dismiss after about 5 seconds, and can be dismissed manually
   without sending a touch to the phone. Confirm no OS notification appears, no notification text
   is logged or persisted, and More -> Notifications still opens the phone's notification shade.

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
8       4     sequence         frame sequence, u32 LE (increments by 1 per Frame; wraps; informational on Config)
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
- A Config packet resets the decoder and installs SPS/PPS, clears the current frame, and requires
  a fresh IDR keyframe before any `Frame` packet is decoded. A `Frame` whose geometry
  (`width`, `height`, or `rotation`) changes also clears the current frame/decoder state and
  re-arms this keyframe requirement. Loss (a gap or rollback in Frame `sequence`, a malformed
  video packet, or a failed delta decode) clears the current frame/decoder state and re-arms the
  requirement. Non-keyframe `Frame` packets while the gate is closed are counted as stale dropped
  frames (not decode errors) and ignored; a failed or empty keyframe decode re-arms the
  requirement while keeping the last good frame. `clear()` resets this state. The Host only
  produces frames for complete access units; malformed H.264 packets are counted and ignored
  without dropping the session or crashing.
- Reference-safe ordered decoding: `Frame` packets decode one at a time in arrival order as they
  are received, with only one decoded frame retained. There is no pending-frame overwrite and no
  unbounded queue. Contiguous motion frames therefore decode in reference order without skipping
  P-frames, so motion references are not torn or smeared. A loss, config, or geometry reset
  requests a fresh keyframe through the existing `VideoFeedback` pressure/sync-frame mechanism;
  the Host resumes rendering only after that fresh IDR keyframe decodes.
- The Mirror View renders the latest decoded RGBA frame aspect-fit with letterboxing/pillarboxing
  (never stretched or cropped) using the frame's `width`/`height`, capped at the phone's native
  pixel dimensions mapped 1:1 to desktop physical pixels through the OS scale factor (never
  upscaled past native). Input mapping maps through the same centered rendered phone rect,
  ignoring letterbox/pillarbox bars, so touch/scroll stay proportional after rotation and the
  Floating Capsule stays anchored to the rendered phone rect. When the video geometry becomes
  known or changes on rotation, the Host opens the Mirror View at the phone's native pixel size
  (1:1) when it fits the available work area, otherwise scales the window down uniformly to fit
  while preserving the phone aspect. The window is freely resizable between a sensible minimum
  and a maximum equal to the phone's native 1:1 size; the Host never upscales past native. On a
  loss, Config, or Frame geometry reset (`width`, `height`, or `rotation`), the Host clears the
  stale current frame before the fresh keyframe decodes, so an old-aspect or stale frame is never
  shown.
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
1       1     pressure         0 = healthy, 1 = backpressure/loss/keyframe recovery observed
2       2     reserved         must be 0
4       4     dropped_frames   u32 LE stale/gated/missing frame packets dropped since last feedback
8       4     decode_errors    u32 LE decode/config failures since last feedback
```

Unknown version, non-zero reserved bytes, `pressure` outside `0..=1`, or any length other than
12 is malformed. It consumes the normal Host->Companion encrypted sequence number and replay
guard; the Companion opens every session frame so gaps/replays are still detected.

- **Host emission**: feedback is emitted immediately when stale dropped frames, decode errors, or
  keyframe recovery requests changed since the previous feedback (`pressure=1`; counters may be
  zero for a config/geometry keyframe request), and otherwise at most once per second while video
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

## Mirror Notifications

`FrameKind::Notification` (`0x0A`) is an encrypted **Companion -> Host** frame carried on the
active session envelope with the normal replay guard. Its plaintext payload is a versioned JSON
UTF-8 object carrying only the app label, title, and text:

```json
{"version":1,"app_label":"Messages","title":"Alex","text":"Dinner at 7?"}
```

- `version` must be `1` (`NOTIFICATION_VERSION = 1`).
- `app_label`, `title`, and `text` are required strings; no other JSON fields are allowed.
- No IDs, actions, icons, timestamps, updates, backfill, or history are carried.
- A malformed payload or unsupported version is rejected as a protocol failure. The Host ignores
  the invalid Notification without tearing down an otherwise healthy Mirror Session: later frames
  and control continue on the same encrypted session.
- The Host displays valid Notifications as transient in-window banners in the top-right of the
  Mirror View, in a stack of at most the three most recent banners, auto-dismissing after about 5
  seconds (`5000` ms) and manually dismissible. Banners are display-only, never use OS
  notifications, and keep content only in memory: never written to disk, logs, or crash reports.
  The Floating Capsule avoids the banner stack and hides if no clear placement fits. The
  separate existing `Nav.Notifications` control that opens the phone notification shade is
  unchanged.
- Shared fixtures for the valid payload, malformed payloads, and unsupported versions live in
  `crates/core/tests/protocol-fixtures.json` under `notifications`, checked byte-for-byte by both
  `crates/core/tests/protocol_fixtures.rs` and Kotlin `ProtocolFixturesTest`.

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
  use their Android keycode. The Companion applies text/actions on `Down` only and ignores `Up`
  so text is not doubled. Through Accessibility it edits the focused editable node's text and
  selection (`ACTION_SET_TEXT`, `ACTION_SET_SELECTION`), uses the IME Enter action when offered
  (else inserts a newline), handles Backspace/Forward Delete/Tab, shift-extended Left/Right,
  Up/Down line movement, Home/End, and Page Up/Down line-page movement over caret/selection,
  maps Ctrl+A to select-all and Ctrl+C/X/V to node copy/cut/paste actions (Ctrl+V works even when
  the Host clipboard is empty because the chord is sent), and requests node scrolling for
  arrows/Page Up/Down on non-editable content. Android Accessibility cannot inject arbitrary
  keycodes, modifier chords, IME composition or game input; unsupported keys are ignored rather
  than claimed.
- **Nav** maps to Android global actions (Home, Back, Recents, Notifications, Quick Settings,
  Lock). `Lock` requires Android 9+; `QuickSettings` uses the global action on Android 12+ and
  falls back to a top-edge shade swipe on older versions.
- **Rotate** is clockwise degrees (multiples of 90). Android Accessibility exposes no API to
  force another app's orientation, so the Companion rotates at system level: it writes
  `Settings.System.USER_ROTATION` to the next clockwise quarter turn from the current display
  rotation and sets `ACCELEROMETER_ROTATION=0` to lock it. The Controller remembers the prior
  auto-rotate and user-rotation settings before overriding them and restores them when
  the Mirror Session ends (End session, Forget, disconnect/link loss, shutdown, or Accessibility
  service teardown); if restore permission/save fails it keeps the pending restore and retries it
  later. This requires the `WRITE_SETTINGS` special access ("Modify system settings"); the
  Companion onboarding card/status lets the user grant it and discloses the temporary
  pause/restore, and without it Rotate reports the missing permission in the UI and leaves
  rotation unchanged. Apps locked to a fixed orientation may ignore the system rotation.
- **VolumeUp/VolumeDown** adjust the Android media stream.
- Control is accepted only on a trusted, `Connected` encrypted session. Host rejects control in
  Disconnected/Pairing/Connecting/Reconnecting; Companion injects only decrypted `Control` frames
  from its active trusted session and cancels any active injected gesture on `endSession`,
  failure, or shutdown.
