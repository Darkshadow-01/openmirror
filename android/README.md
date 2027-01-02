# OpenMirror Android Companion

Kotlin app shell with a JVM-testable protocol layer matching the Rust core.

## Requirements

- JDK 21 (Gradle targets Java/Kotlin 17 bytecode)
- Gradle 8.9 (no wrapper jar is committed)
- Android SDK with platform 35 installed

## Build and test

Run the unified check from the repository root (also runs the Rust checks):

```bash
bash scripts/check.sh
```

Or run only the Android build/unit tests with `ANDROID_HOME` set to your Android SDK:

```bash
ANDROID_HOME=/var/home/darkshadow/Android/Sdk gradle -p android --no-daemon :app:assembleDebug :app:testDebugUnitTest
```

Debug APK: `android/app/build/outputs/apk/debug/app-debug.apk`

`local.properties` is ignored and must not be committed; Gradle discovers the SDK via
`ANDROID_HOME` (or `ANDROID_SDK_ROOT`).

## Protocol package

`com.openmirror.protocol` implements:

- `Wire.kt`: `[u32 LE length][u8 FrameKind][payload]` framing and bincode 1.x control payloads
- `Crypto.kt`: X25519, HKDF-SHA256, ChaCha20-Poly1305, combined fingerprint and 6-word/6-digit SAS
- `Pairing.kt`: QR `PairingPayload`, pairing messages and host/companion handshakes
- `Session.kt`: reconnect handshake, directional `EncryptedSession`, and `SessionStateMachine`
- `Replay.kt`, `Trust.kt`: monotonic replay guard and in-memory trust store

Crypto uses BouncyCastle (`bcprov-jdk18on`); JSON uses `kotlinx-serialization-json`.

## Shared cross-language fixtures

- `crates/core/tests/crypto-vectors.json` is consumed unchanged by both
  `crates/core/tests/crypto_vectors.rs` and Kotlin `CryptoVectorsTest`.
- `crates/core/tests/protocol-fixtures.json` covers wire frames, pairing/session handshakes,
  control payloads and encrypted envelopes, and is checked by Rust
  `crates/core/tests/protocol_fixtures.rs` and Kotlin `ProtocolFixturesTest`.

Changing protocol behavior requires updating the Rust core and fixture, then confirming both
the Rust and Kotlin suites pass.

## Companion pairing and session shell

`com.openmirror.app` adds the v1 Companion shell on top of the protocol package:

- `CompanionController.kt`: JVM-testable state machine for QR Pairing, SAS confirm/reject,
  LAN reconnect, USB/AOA, ADB intent fallback, End session, and Forget Trust over injected
  `Link`/`TrustStore` seams.
- `AdbLaunch.kt`: parses `openmirror.adb.port` / `openmirror.pairing_payload` intent extras
  used by the Host's ADB Link fallback (loopback connect, one-time pairing or trusted reconnect).
- `Link.kt`: `TcpLink` framed byte stream to the Host LAN listener.
- `Identity.kt` / `FileTrustStore.kt`: Companion identity private key wrapped by a
  non-exportable Android Keystore AES-GCM key; Host public keys/endpoints stored in
  app-private `files/trust.json` (no private keys). Saves stage the next map, create the temporary
  file owner-only (`0600` on POSIX), write/sync it, and atomically rename it before committing
  memory, so a failed add/remove leaves both memory and disk on the old state and throws.
- `NsdDiscovery.kt`: Android `NsdManager` discovery for `_openmirror._tcp.local.`, including the
  Host `identity` TXT property and clearing seen state on `onServiceLost` so rediscovery emits
  again; generic TXT-less ads are only used when one LAN-paired trusted Host exists.
- `QrAnalyzer.kt` / `LuminanceRotation.kt`: CameraX analysis + ZXing core QR decoding.
- `ScannerOverlayLayout.kt`: pure JVM-tested viewfinder placement (centered square clear of the
  guidance panel for the current viewport); `MainActivity` draws the dimmed viewfinder with
  white corner brackets and alignment guidance around the unchanged `QrAnalyzer` decode path.
- `MainActivity.kt`: minimal single-screen Companion with prominent Pairing actions (QR scan/USB)
  or Connected state, collapsible secondary sections collapsed by default (**Permissions & setup**
  for Control access, Rotation control, and Notification access; **Trusted desktops** with
  Reconnect/Forget), SAS confirmation, runtime CAMERA permission, camera error/retry, and the
  MediaProjection consent launcher (including notifications permission and denial/retry UI).
  `CompanionUiState.kt` holds the pure JVM-tested collapsed/expanded section state.
- `MirrorForegroundService.kt` / `VideoEncoding.kt`: foreground notification with an **End
  session** action (PendingIntent to the service using `FLAG_UPDATE_CURRENT or
  FLAG_IMMUTABLE`; stops capture/MediaProjection/service and ends the active Mirror Session
  while preserving Trust and returning the UI to Pairing), virtual display, MediaCodec H.264
  encoder (Baseline, no B-frames, ~720p short side, 30 fps, 2 Mbps start, 1 s I-frame interval),
  Annex-B config/frame packet emission over the encrypted session, `DisplayManager.DisplayListener`
  + configuration-change rotation detection that reconfigures the encoder/virtual display and
  emits Config + keyframe with the new rotation/dimensions, and the pure AIMD bitrate controller
  (400 kbps min, 6 Mbps max, 3/4 decrease on Host `VideoFeedback` pressure, +200 kbps healthy
  recovery) applied through MediaCodec parameters.
- `CompanionController.kt`: waits for the Host video capability, starts capture on Connected,
  sends encrypted `Video` packets, routes encrypted Host `VideoFeedback` frames to the capture
  controller, sends/receives encrypted `TrustRevoke` frames on Forget (removing the peer's
  pin/endpoint only after the local save succeeds, then stopping capture/control/retries), reports
  a local Forget save failure without tearing down the session, and tears down to an honest Failed
  state if a received revoke cannot be persisted. It stops capture/encoder/service on End session,
  failure, or link drop. It marks AOA and ADB sessions as USB Links, matches mDNS discoveries by
  advertised Host identity, lets LAN preempt active USB Links, and allows manual Reconnect from the
  Failed screen.
- `RotationController.kt` / `MainActivity.kt`: pure JVM-testable rotation decision/controller
  behind a fake `RotationSettings` seam; `AndroidRotationSettings` writes
  `Settings.System.USER_ROTATION` and `ACCELEROMETER_ROTATION` through the declared
  `WRITE_SETTINGS` special access. Rotate pauses auto-rotate, remembers the prior
  auto-rotate/user-rotation state, and restores it when the Mirror Session ends, the Companion
  shuts down, or the Accessibility service unbinds; a failed restore is kept pending and retried
  with the shared backoff, on app resume, and on service reconnect. The **Permissions & setup**
  section and connected state disclose this pause/restore and show grant/status/actions for
  **Modify system settings**;
  `ControlAccessibilityService` handles `ControlEvent.Rotate` through this controller with an
  honest error toast/status when access is missing.
- `ControlAccessibilityService.kt` / `KeyInjectionPlanner.kt`: pure key/selection planning plus
  Accessibility execution for focused-node text edits (including Up/Down and Page Up/Down
  caret/selection movement by line), selections, Ctrl+A/C/X/V node actions, and non-editable
  scroll actions; Down/Up events never double-apply text, and unsupported arbitrary key
  injection is ignored and documented.
- `MirrorNotificationListenerService.kt` / `NotificationForwardPlanner.kt`:
  `NotificationListenerService` declared with `BIND_NOTIFICATION_LISTENER_SERVICE` maps posted
  notifications to pure candidate fields (app label, title, text) and forwards them as encrypted
  `Notification` frames through `CompanionController` only while a trusted Mirror Session is
  Connected. The process-wide planner seeds `activeNotifications` on listener connect without
  forwarding, skips the Companion's own package (using the runtime package name), ongoing/
  foreground-service notifications, group-summary duplicates, updates/removals, and
  notifications posted while disconnected (no backfill on connect), and bounds its seen-key set;
  covered by JVM tests. Notification content is never
  logged or written to disk. `MainActivity` includes the optional **Notification access** card in
  **Permissions & setup** with honest enabled/disabled status and a link to system
  notification-listener settings; Pairing, mirroring, and control work without the grant.

## Manual physical-device smoke test (LAN live video)

Requires a desktop Host and an Android phone on the same LAN with a built APK.

1. Build the Host and APK:
   ```bash
   cargo build -p openmirror-desktop
   ANDROID_HOME=/var/home/darkshadow/Android/Sdk gradle -p android --no-daemon :app:assembleDebug
   ```
2. Start the Host (`cargo run -p openmirror-desktop`) and install the debug APK on the phone:
   `adb install -r android/app/build/outputs/apk/debug/app-debug.apk`.
3. Confirm the Companion's default Pairing view surfaces **Scan QR code** and **Connect with USB**
   prominently, with **Permissions & setup** (Control access, Rotation control, Notification
   access) and **Trusted desktops** (when hosts are saved) collapsed. Expand each section and
   confirm every card, trusted host Reconnect/Forget action, and honest enabled/disabled status is
   reachable; collapse them again. In the Pairing view scan the Host QR code and confirm the
   matching SAS on both devices. Allow notifications if prompted.
4. When the Android MediaProjection consent dialog appears, approve "Start now". The foreground
   notification "Mirroring screen" stays visible; the Host Mirror View should show the live phone
   screen with correct aspect (letterboxed/pillarboxed, never stretched).
5. Tap **End session** in the Companion (or **End session** on the "Mirroring screen" foreground
   notification): the Host clears the mirrored frame immediately and shows Reconnecting; the
   notification disappears, capture stops, the Companion returns to Pairing, and Trust is kept.
6. Rotation: while mirroring, rotate the phone (enable auto-rotate and turn portrait -> landscape
   -> portrait; also try 180°). The Host Mirror View must re-fit to the new aspect promptly after
   the new keyframe, never stretch or keep showing an old-aspect frame, and taps/drags/scrolls
   must land on the same visual point on the phone after each rotation.
7. Rotation control: expand **Permissions & setup** on the Pairing or Connected screen and grant
   **Modify system settings** from the Rotation control card. Enable Android auto-rotate, press
   Rotate on the Host, and confirm the phone rotates 90° clockwise with auto-rotate paused. End
   the Mirror Session (or forget/disconnect/disable Accessibility) and confirm auto-rotate and the
   prior user rotation are restored. While rotated, revoke the permission, end the session, and
   confirm the orientation stays locked; grant the permission again and return to the app to
   confirm the pending restore completes. Revoke the permission while connected and press Rotate:
   the orientation stays unchanged and the Companion shows the missing-access message.
8. Adaptive bitrate and reference-safe motion: keep a screen with motion updating (e.g. a video
   or fling a list) and throttle the network or saturate the link so Host frames drop/backpressure
   occurs. Confirm motion stays free of torn/smeared references (ordered decode, not newest-frame
   skipping). The Host emits encrypted `VideoFeedback` with pressure; the Companion lowers the
   encoder bitrate in steps toward 400 kbps, then recovers gradually toward 6 Mbps once the link
   is healthy again, and requests a fresh sync frame. On frame loss, Config change, or rotation,
   confirm the Host clears the stale frame, requests that sync frame, and resumes only after the
   fresh IDR keyframe decodes (no persistent stale/smeared frame). Interaction should stay
   responsive; inspect `dumpsys media.metrics`/logcat or temporarily log
   `AdaptiveBitrateController` decisions to confirm the bitrate changes if needed.
9. Optional failure checks: deny/cancel the MediaProjection consent prompt (the Companion shows
   "Screen capture permission was denied." with Try again), and stop screen sharing from the
   Android status bar during a session (the Companion reports the error and releases capture
   while the Host clears the stale frame).
10. Optional Mirror Notifications: expand **Permissions & setup** on the Pairing or Connected
    screen, confirm the **Notification access** card shows disabled and links to system
    notification-listener settings, and that Pairing, mirroring, and control still work without
    the grant. Grant access, return and confirm the summary and card show notifications on. While
    Connected to a trusted Host, post a new notification (for example
    from another app) and confirm the Host shows a Mirror Notification banner with app label,
    title, and text. Confirm updates/removals, the Companion's own foreground notification,
    ongoing notifications, group-summary duplicates, and pre-existing notifications on connect
    are not forwarded; disconnect and post another notification and confirm nothing is sent.
11. QR presentation and camera scan: on the Host Pairing card confirm the QR renders with a sharp
    module grid at OS scaling, a white four-module quiet zone, clean centered framing, and a
    countdown that warns near expiry; tap Refresh to confirm a fresh QR renders immediately, and
    trigger pairing failure/expiry to confirm the error state and Try again recover without
    pinning Trust. On the Companion tap **Scan QR code** and confirm the dimmed viewfinder is
    centered clear of the bottom guidance panel with white corner brackets and alignment
    guidance; verify scanning works at several distances, angles, and bright/glare conditions.
    Tap Cancel to return to Pairing, and deny camera permission to confirm Camera unavailable
    with Retry/Back. Camera scan reliability and visual clarity require this manual check.

### Latency and hardware verification (measured status)

Glass-to-glass latency on physical hardware is **not measured** (no phone/Link available in the
development environment), so both targets are unverified and not claimed met or missed:

| Link | Target (glass-to-glass) | Measured on physical hardware | Status |
| --- | --- | --- | --- |
| USB Link (AOA/ADB) | 30–50 ms | Not measured | Unverified; target not claimed met |
| LAN Link | 60–120 ms | Not measured | Unverified; target not claimed met |

- Android hardware MediaCodec H.264 encoding is compile/JVM-test only here; it was not run on a
  phone. The encoder uses Baseline, ~720p short side, 30 fps, 2 Mbps start, 1 s I-frame interval,
  CBR when the encoder reports support, realtime priority 0, a sync frame on start/reconfigure, and
  the existing AIMD bitrate range (400 kbps–6 Mbps) driven by Host `VideoFeedback`.
- Host hardware decoder status (`VA-API`, Media Foundation, VideoToolbox) and the measured
  software-decode fallback cost are recorded in `README.md` ("Latency and hardware verification
  (measured status)").
- The repository records the reproducible Host decode measurement and the camera-based
  glass-to-glass procedure in `README.md`; publish measured USB Link and LAN Link numbers there
  honestly, including any miss.

## Manifest

The manifest declares internet/network/multicast/camera access, foreground media-projection
service support, the accessibility service used for input injection, the notification listener
service (guarded by `BIND_NOTIFICATION_LISTENER_SERVICE`) used for optional Mirror Notification
forwarding, and the `WRITE_SETTINGS` special access used for system rotation control. No Google
Play services are required.
