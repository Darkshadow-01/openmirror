# Phase 4 — macOS & iOS Companion (Developer Mode Control Day 1)

Status: **Swift companion modules, macOS build guide, and desktop iOS setup modal implemented; Xcode signing & device builds run on macOS**

## 1. Architecture Summary

| Component | Technology | Role |
|---|---|---|
| `ios-app/OpenMirrorApp/Crypto/SessionCrypto.swift` | Apple **CryptoKit** | `X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305` with strict monotonic replay guard (matches Rust `ring` & Android BouncyCastle) |
| `ios-app/OpenMirrorApp/Network/QuicMirrorServer.swift` | **Network.framework** | Encrypted QUIC listener on port `7200` + Bonjour `_openmirror._tcp.local` TXT record |
| `ios-app/OpenMirrorApp/Control/DeveloperModeBridge.swift` | Local WDA / XCTest HTTP bridge | Day-one tap/Home injection over Developer Mode runner on device localhost `8100` |
| `ios-app/BroadcastExtension/BroadcastUploadHandler.swift` | **ReplayKit + VideoToolbox** | Real-time H.264 encode (no B-frames) keeping extension safely below **50 MB** Jetsam limit |
| `packaging/macos/README.md` | VideoToolbox + Metal | Signed/notarized `.dmg` build, macOS Keychain, `UserNotifications` |

## 2. Wire Parity Check (CryptoKit ↔ Rust Core)

- Key info labels match OpenMirror's TRD exactly:
  - `openmirror-v1-d2s-enc` (32-byte key)
  - `openmirror-v1-s2d-enc` (32-byte key)
- Nonce: 12-byte little-endian sequence number (strictly monotonic; duplicates/rollbacks rejected).
- SAS fingerprint: first 6 bytes (12 hex chars) of `SHA-256(initiator_pub || responder_pub)`.

## 3. Desktop Onboarding & Verification

- Use **Settings → Platforms → Setup guide** to step through the persisted 5-step iOS Developer Mode + ReplayKit checklist (`IosSetupModal`).
- On macOS with Xcode installed, create the Xcode workspace linking `OpenMirrorApp` and `BroadcastExtension` targets under a shared App Group container, configure the local Unix socket relay in `forwardEncodedSample`, and verify with the existing `crypto-vectors.json` test vectors.
