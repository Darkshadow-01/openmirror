# Track: Build Phases 1-6 — Foundation through Alpha Release

## Overview
Complete the OpenMirror project from current state (partial Phase 3) through Phase 6 (Alpha Polish), delivering a working end-to-end USB mirroring demo with E2E encryption, basic interactive control, and alpha-ready release artifacts.

## Current State
- **Phase 1 (Foundation):** Mostly complete — monorepo, CI, crypto primitives, wire protocol
- **Phase 2 (Android Core):** Mostly complete — ADB server APK, MediaProjection, H.264 encode
- **Phase 3 (Desktop Render):** Mostly complete — Tauri shell, wgpu, FFmpeg decode (blocked by Specta)
- **Phase 4 (Control & Crypto):** Not started
- **Phase 5 (WiFi Transport):** Not started
- **Phase 6 (Alpha Polish):** Not started

## Primary Goal
**Working Demo:** End-to-end USB mirroring with interactive control and E2E encryption, suitable for alpha release.

## Functional Requirements

### Phase 3 Completion (Priority 1)
- [ ] FR-3.1: Fix Specta build blocker (downgrade or wait for Rust 1.90)
- [ ] FR-3.2: Verify wgpu render pipeline works end-to-end
- [ ] FR-3.3: Dashboard UI shows connected devices and sessions
- [ ] FR-3.4: Mirror view renders Android screen in real-time

### Phase 4: Control & Encryption (Priority 2)
- [ ] FR-4.1: E2E encryption integrated into session handshake
- [ ] FR-4.2: X25519 key exchange + ChaCha20-Poly1305 AEAD on all frames
- [ ] FR-4.3: SAS fingerprint display in desktop UI
- [ ] FR-4.4: Touch input injection (tap, drag, scroll)
- [ ] FR-4.5: Keyboard input injection
- [ ] FR-4.6: Coordinate mapping (desktop canvas → Android screen)

### Phase 6: Alpha Polish (Priority 3)
- [ ] FR-6.1: Signed macOS .dmg, Windows .msi, Linux .AppImage
- [ ] FR-6.2: GitHub repository made public
- [ ] FR-6.3: README with demo GIF and install instructions
- [ ] FR-6.4: CHANGELOG.md for v0.1.0-alpha
- [ ] FR-6.5: Device compatibility matrix (Pixel 6/7/8, Samsung S23/S24)

## Non-Functional Requirements

### Performance
- [ ] NFR-1.1: USB latency P50 ≤ 15ms (capture to render)
- [ ] NFR-1.2: Frame rate ≥ 30fps during normal use

### Security
- [ ] NFR-2.1: All frames encrypted with AEAD after handshake
- [ ] NFR-2.2: No plaintext transport mode
- [ ] NFR-2.3: Private keys stored in OS keychain only

### Compatibility
- [ ] NFR-3.1: Android 5.0+ (API 21+) support
- [ ] NFR-3.2: macOS, Windows, Linux desktop support

## Acceptance Criteria

### Working Demo Criteria
- [ ] AC-1: Plug in Android phone → mirror appears within 5 seconds
- [ ] AC-2: Tap on desktop → tap registered on Android
- [ ] AC-3: Type on keyboard → text appears in Android app
- [ ] AC-4: All traffic encrypted (verifiable via packet capture)
- [ ] AC-5: Session disconnects cleanly on USB removal

### Alpha Release Criteria
- [ ] AC-6: Signed binaries for all 3 desktop platforms
- [ ] AC-7: Public GitHub repo with MIT/Apache-2.0 license
- [ ] AC-8: README with screenshots, install instructions, known issues
- [ ] AC-9: Tested on Pixel 7, Samsung S23 (minimum)

## Out of Scope
- WiFi mirroring (Phase 5) — deferred to next track
- iOS support (Phases 7-8) — deferred to next track
- Audio forwarding (Phase 9) — deferred
- CLI/gRPC API (Phase 9) — deferred
- Performance optimization (Phase 10) — deferred
- Session recording (Phase 11) — deferred
- Relay server — deferred

## Dependencies
- Specta resolution (downgrade to rc.21 or wait for Rust 1.90)
- Physical Android device for testing
- Apple Developer ID for macOS signing (or skip signing for alpha)
