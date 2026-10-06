# Changelog

## Unreleased

### Added
- Device-frame presentation (F4.9): true-aspect device screen inside a rounded bezel (radius 24–48px clamped, 5px shadow ring) centered over a theme backdrop — macOS iPhone Mirroring style
- Session scale modes: Fit (default) / Native / Integer — toolbar-cyclable, persisted via `defaultScaleMode` (F4.4)
- iOS read-only banner anchored to the device frame ("iPhone screen — view only | Control requires companion setup →")
- Pre-first-frame placeholder at the device's last-known aspect (no layout jump when frame 1 arrives)

### Changed
- Touch mapping: canvas-relative proportional contract — bezel/backdrop/viewport/DPR never enter the transform (pixel-exact in every scale mode, NaN/Inf guarded)
- Rotation and scale-mode changes animate over 150ms (instant under reduced-motion)
- Connection/SAS overlays anchor to the device frame instead of the viewport

### Fixed
- `take_screenshot` always failed ("encoder timebase is not set") — time base set before PNG encode
- SecurityPanel "I've verified this code" button invisible in light theme (undefined `--color-primary` → `--color-brand`)

## 0.3.0 (2026-09-20)

### Added
- TOFU trust model: peer identity persistence (desktop: ~/.openmirror/trusted_peers, companion: SharedPreferences)
- Auto-verify SAS on reconnect for trusted peers (Apple-style, no QR required)
- Companion settings screen: nickname, resolution preference (Auto/720p/1080p/1440p), bitrate cap (1-20 Mbps)
- Companion settings: trust management (view/remove trusted desktop)
- Connection migration: QUIC endpoint binds 0.0.0.0 for WiFi roaming
- mDNS nickname TXT record (companion settings → network advertisement)
- TLS handshake signature verification (was: assertion-only)
- Tauri CSP: Content Security Policy set in tauri.conf.json

### Changed
- Companion notification: dynamic status text, Stop action button
- Companion onConnected callback: includes trusted boolean
- Desktop SecurityPanel: listens for session:auto-trusted event
- SessionState: tracks current_serial + peer_pubkey for trust persistence

### Fixed
- BouncyCastle encrypt/decrypt: returns null on failure (was: exception propagation)
- Mutex lock: .lock().unwrap() → .lock().unwrap_or_else(|e| e.into_inner()) across 27 call sites
- QUIC video read timeout: 10s deadline prevents hanging on stalled streams
- GPU converter race condition: atomic flag guards shader compilation
- FrameQueue: watch channel replaces Notify for reliable wakeup

### Security
- Trusted peer file permissions: 0600 (file), 0700 (directory)
- rustls pinned to =0.23.45 (was 0.23.41, RUSTSEC-2026-0285)
- known_hosts file: SHA-256 cert fingerprint persistence with 0600 perms

## 1.0.0 (2026-07-09)

### Added
- iOS companion app with read-only mirroring via ReplayKit
- iOS QUIC server with TLS certificate generation
- iOS USB transport via usbmuxd protocol
- Audio forwarding: Android → Desktop via Opus encoding
- CLI commands: devices, connect, input, screenshot, record, sessions
- gRPC API definition (proto/openmirror.proto)
- Latency profiler with P50/P95 measurement
- 5-step onboarding wizard with progress indicator
- Empty state variants (no devices, no sessions, connection failed)
- System tray icon with Quit and Show Window
- Documentation site (mdbook)
- Wire Protocol v1.0 specification
- Replay protection (sequence number monotonicity)
- Bitrate adaptation based on encode time
- Encoder reset on resolution change
- Realtime priority for Android MediaCodec

### Changed
- Upgraded to Tauri 2.0
- Improved frame queue with backpressure

## 0.2.0 (2026-07-09)

### Added
- WiFi mirroring via QUIC transport (quinn + rustls)
- mDNS device discovery (_openmirror._tcp.local)
- Adaptive bitrate estimation (1-20 Mbps range)
- Transport trait abstraction (USB and WiFi share common interface)
- Android companion app with Activity UI and QUIC server
- NsdManager mDNS advertisement for WiFi discovery
- Desktop WiFi discovery command (start_wifi_discovery)
- Desktop WiFi connection command (connect_wifi)
- Security UI: SAS fingerprint displayed after handshake
- Diagnostics CLI command (`openmirror --diagnostics`)
- Linux packaging scripts (.deb, .AppImage)
- Device compatibility matrix
- Crash reporter (opt-in, sentry)

## 0.1.0-alpha (2026-07-09)

### Added
- WiFi mirroring via QUIC transport (quinn + rustls)
- mDNS device discovery (_openmirror._tcp.local)
- Adaptive bitrate estimation (1-20 Mbps range)
- Transport trait abstraction (USB and WiFi share common interface)
- Android companion app with Activity UI and QUIC server
- NsdManager mDNS advertisement for WiFi discovery
- Desktop WiFi discovery command (start_wifi_discovery)
- Desktop WiFi connection command (connect_wifi)
- Security UI: SAS fingerprint displayed after handshake

## 0.1.0-alpha (2026-07-09)

### Added
- USB screen mirroring with E2E encryption (X25519 + ChaCha20-Poly1305)
- HKDF-SHA256 session key derivation (desktop and Android aligned)
- Touch input injection: tap and swipe via ADB
- Keyboard input injection: ~40 key mappings (letters, digits, arrows, modifiers)
- Scroll input injection: swipe gesture via ADB
- Dashboard UI: device list, session management, toolbar auto-hide
- Full screen capture including status bar and navigation bar
- F11 fullscreen toggle, Ctrl+W disconnect

### Fixed
- HKDF KDF mismatch between Rust and Android (was using plain HMAC-SHA256)
- TCP write-half closing causing "connection closed" after first frame
- Navigation bar touch coordinates (use getRealMetrics for full screen)
- Android SocketServer EOF disconnect handling

### Known Limitations
- Touch injection via ADB (adds ~50-100ms latency vs native injection)
- INJECT_EVENTS permission requires system signature (not available on stock devices)
- Scroll injection is approximate (swipe-based, not pixel-precise)
- WiFi mirroring: QUIC server in Kotlin, needs testing on device
- No iOS control (read-only in future)
