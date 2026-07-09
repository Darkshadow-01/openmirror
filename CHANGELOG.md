# Changelog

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
