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

## Manifest

The manifest declares internet/network access, foreground media-projection service support,
and the accessibility service used for input injection. No Google Play services are required.
