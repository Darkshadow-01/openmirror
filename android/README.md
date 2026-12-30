# OpenMirror Android Companion

Kotlin app shell with a JVM-testable protocol layer matching the Rust core.

## Requirements

- JDK 21 (Gradle targets Java/Kotlin 17 bytecode)
- Gradle 8.9 (no wrapper jar is committed)
- Android SDK with platform 35 installed

## Build and test

Set `ANDROID_HOME` to your Android SDK and run from the repository root:

```bash
ANDROID_HOME=/var/home/darkshadow/Android/Sdk gradle -p android :app:assembleDebug :app:testDebugUnitTest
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
- `Link.kt`: `TcpLink` framed byte-stream transport to the Host LAN listener.
- `Identity.kt` / `FileTrustStore.kt`: Companion identity private key wrapped by a
  non-exportable Android Keystore AES-GCM key; Host public keys/endpoints stored in
  app-private `files/trust.json` (no private keys).
- `NsdDiscovery.kt`: Android `NsdManager` discovery for `_openmirror._tcp.local.`.
- `QrAnalyzer.kt` / `LuminanceRotation.kt`: CameraX analysis + ZXing core QR decoding.
- `MainActivity.kt`: card-based Pairing UI, SAS confirmation, Connected session shell,
  runtime CAMERA permission, camera error/retry, trusted desktop Reconnect/Forget, and the
  MediaProjection consent launcher (including notifications permission and denial/retry UI).
- `MirrorForegroundService.kt` / `VideoEncoding.kt`: foreground notification, virtual display,
  MediaCodec H.264 encoder (Baseline, no B-frames, ~720p short side, 30 fps, ~2 Mbps, 1 s
  I-frame interval), and Annex-B config/frame packet emission over the encrypted session.
- `CompanionController.kt`: waits for the Host video capability, starts capture on Connected,
  sends encrypted `Video` packets, and stops capture/encoder/service on End session, failure, or
  link drop.

## Manual physical-device smoke test (LAN live video)

Requires a desktop Host and an Android phone on the same LAN with a built APK.

1. Build the Host and APK:
   ```bash
   CARGO_TARGET_DIR=/var/tmp/openmirror-target/t127 cargo build -p openmirror-desktop
   ANDROID_HOME=/var/home/darkshadow/Android/Sdk gradle -p android :app:assembleDebug
   ```
2. Start the Host (`cargo run -p openmirror-desktop`) and install the debug APK on the phone:
   `adb install -r android/app/build/outputs/apk/debug/app-debug.apk`.
3. In the Companion, scan the Host QR code and confirm the matching SAS on both devices.
   Allow notifications if prompted.
4. When the Android MediaProjection consent dialog appears, approve "Start now". The foreground
   notification "Mirroring screen" stays visible; the Host Mirror View should show the live phone
   screen with correct aspect (letterboxed/pillarboxed, never stretched).
5. Tap **End session** in the Companion: the Host clears the mirrored frame immediately and shows
   Reconnecting; the "Mirroring screen" notification disappears and capture stops.
6. Optional failure checks: deny/cancel the MediaProjection consent prompt (the Companion shows
   "Screen capture permission was denied." with Try again), and stop screen sharing from the
   Android status bar during a session (the Companion reports the error and releases capture
   while the Host clears the stale frame).

## Manifest

The manifest declares internet/network/multicast/camera access, foreground media-projection
service support, and the accessibility service used for input injection. No Google Play
services are required.
