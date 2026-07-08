# Technology Stack: OpenMirror

---

## 1. Core Engine (Rust)

| Component | Technology | Version | Purpose |
|-----------|------------|---------|---------|
| Async Runtime | tokio | 1.x | Async I/O, task scheduling |
| QUIC Transport | quinn | 0.11+ | WiFi/WAN transport with TLS 1.3 |
| TLS | rustls | 0.23+ | Pure Rust TLS, no OpenSSL |
| Cryptography | ring | 0.17 | X25519, HKDF, ChaCha20-Poly1305 |
| mDNS Discovery | mdns-sd | — | Pure Rust mDNS/DNS-SD |
| Video Decode | ffmpeg-next | 7.x | FFI to FFmpeg for hwaccel decode |
| GPU Rendering | wgpu | 22.x | Vulkan/Metal/D3D12 abstraction |
| gRPC API | tonic | 0.12 | gRPC server for CLI/automation |
| HTTP API | axum | 0.7 | REST API for settings, relay server |
| Serialization | serde + bincode | — | Config: JSON; wire protocol: bincode |
| Local Database | sqlx + SQLite | 0.8 | Persistent device registry, session logs |
| Logging | tracing | 0.1 | Structured, async-aware logging |
| Error Handling | anyhow + thiserror | — | Clean error propagation |
| Config | config crate | — | Layered config: defaults, file, env vars |

### Workspace Structure
```
openmirror/
├── Cargo.toml          (workspace root)
├── crates/
│   ├── core/           (pure library, no binary deps)
│   ├── desktop/        (Tauri app, depends on core)
│   ├── cli/            (binary, depends on core)
│   └── relay/          (binary, depends on core, AGPL-3.0)
└── docs/
```

---

## 2. Desktop Application (Tauri)

| Layer | Technology | Version | Purpose |
|-------|------------|---------|---------|
| App Shell | Tauri | 2.x | Cross-platform native window, IPC, system tray |
| UI Framework | React | 18.x | Component model, state management |
| Language | TypeScript | 5.x | Type safety, contributor productivity |
| Build Tool | Vite | 5.x | Fast HMR, small bundle |
| State Management | Zustand | 4.x | Lightweight, no Redux boilerplate |
| UI Primitives | Radix UI | 1.x | Accessible, unstyled component primitives |
| Styling | Tailwind CSS | 3.x | Utility-first, dark mode via dark: prefix |
| Icons | Lucide React | — | Consistent icon set |
| Type-safe IPC | tauri-specta | 2.x | Auto-generates TypeScript bindings from Rust |

### Video Rendering (Native Rust)
- wgpu for GPU-accelerated rendering
- YUV→RGB conversion via WGSL shader
- Native child window embedded in Tauri window
- Hardware decode: VideoToolbox (macOS), D3D11VA (Windows), VAAPI (Linux)

---

## 3. Android Server (Kotlin)

| Component | Technology | Purpose |
|-----------|------------|---------|
| Language | Kotlin 1.9+ | JVM target for app_process |
| Screen Capture | MediaProjection API | Android 5.0+ (API 21+) |
| Encoding | MediaCodec H.264/H.265 | Hardware-accelerated |
| Input Injection | InputManager (reflection) | Tap, keyboard, scroll injection |
| Transport | Java NIO sockets | ADB socket tunnel |
| Build | Gradle + Kotlin DSL | Separate build for server vs companion |

### APK Types
- **server-apk:** ADB mode, no UI, pushed via ADB
- **companion-apk:** Play Store mode, has UI, requires MediaProjection grant

---

## 4. iOS Companion (Swift)

| Component | Technology | Purpose |
|-----------|------------|---------|
| Language | Swift 5.9+ | Modern iOS development |
| Screen Capture | ReplayKit (RPBroadcastUploadExtension) | User-initiated screen broadcast |
| Encoding | VideoToolbox (VTCompressionSession) | H.264 hardware encode |
| Networking | Network.framework (NWConnection) | QUIC and TCP connections (iOS 15+) |
| Discovery | NetService (Bonjour) | mDNS advertisement |
| IPC (ext ↔ app) | Darwin socket / App Group container | Frame relay from extension to main app |

### Targets
- **OpenMirrorApp:** Main app (SwiftUI)
- **BroadcastExtension:** RPBroadcastUploadExtension

---

## 5. Relay Server (Rust, AGPL-3.0)

| Component | Technology | Purpose |
|-----------|------------|---------|
| Server Framework | axum 0.7 | HTTP signaling endpoints |
| QUIC Relay | quinn | Peer relay, all traffic ciphertext |
| Auth | JWT + Ed25519 | Subscription token verification |
| Database | PostgreSQL (via sqlx) | Relay token management, usage metering |
| Observability | tracing → OpenTelemetry | Metrics + traces export |

### Deployment
- Single binary, Docker-deployable
- Helm chart for Kubernetes
- Stateless: horizontally scalable

---

## 6. Database

### Local (SQLite)
- **Location:** $XDG_DATA_HOME/openmirror/openmirror.db (Linux)
- **ORM:** sqlx (query macros, compile-time checking)
- **Encryption:** SQLCipher for at-rest encryption
- **Migrations:** sqlx migrate (embedded in binary)

### Relay (PostgreSQL)
- **Version:** 16+
- **ORM:** sqlx (same as local)
- **Connection Pool:** 5-20 connections

---

## 7. CI/CD (GitHub Actions)

### On Every PR
- `cargo fmt --check`
- `cargo clippy --workspace -- -D warnings`
- `cargo test --workspace`
- `cargo audit`
- Build desktop app (matrix: ubuntu, windows, macos)

### On Merge to Main
- All PR checks
- Build and sign release binaries
- Upload to GitHub Releases
- Trigger Docker image build for relay server

---

## 8. Distribution

| Platform | Format | Notes |
|----------|--------|-------|
| macOS | .dmg | Notarized, signed with Developer ID |
| Windows | .msi | Signed with EV certificate |
| Linux | .AppImage, .deb, .rpm | Universal AppImage |
| Android Server | .apk | GitHub Releases, pushed via ADB |
| Android Companion | .apk | Google Play Store |
| iOS | .ipa | Apple App Store (primary), AltStore (backup) |
| Relay | Docker | ghcr.io/openmirror/relay:latest |

---

## 9. Key Dependencies

### Rust Crates
- **ring:** Formally verified crypto (ChaCha20-Poly1305 AEAD, HKDF-SHA256)
- **x25519-dalek:** X25519 ECDH key exchange
- **zeroize:** Secure memory zeroing for key material
- **proptest:** Property-based testing for crypto correctness
- **quinn:** QUIC transport (v0.11+ API stability)
- **wgpu:** GPU rendering (Vulkan/Metal/D3D12)
- **tokio:** Async runtime (battle-tested)
- **sqlx:** Compile-time checked SQL

### External Libraries
- **libimobiledevice (LGPL 2.1):** iOS USB tunneling on desktop
- **ffmpeg (LGPL 2.1):** Hardware-accelerated video decode

### Version Pinning
- **rust-toolchain.toml:** Pinned Rust version
- **Cargo.lock:** Committed (reproducible builds)

---

## 10. Security Constraints

- **No plaintext transport:** AEAD enforced in core; bypass = compile error
- **No custom crypto:** All operations use ring (formally verified)
- **No private keys in SQLite:** OS keychain only
- **No telemetry without explicit opt-in**
- **No logging of secrets or session keys**
- **SQLite encrypted at rest** using SQLCipher
- **cargo audit** runs on every PR
