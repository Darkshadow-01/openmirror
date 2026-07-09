# Track: Build Phases 7–12 — iOS Companion through v1.0 Release

## Overview
Complete the OpenMirror project from post-Phase 6 (Android USB + WiFi + Alpha) through Phase 12 (v1.0 Release), delivering iOS mirroring (read-only), Android audio forwarding, CLI/gRPC automation, performance targets, UI polish, session recording, and signed release binaries.

## Current State
- **Phase 1–6:** Complete — Android USB/WiFi mirroring, E2E encryption, Tauri desktop, QUIC transport, alpha release artifacts
- **Phase 7–11:** Greenfield (~0–5%)
- **Phase 12:** ~40% (CI pipeline exists, no signing/SBOM)

## Primary Goal
**v1.0 Release:** Signed binaries for all platforms, iOS mirroring (read-only), Android audio, CLI automation, ≤15ms USB / ≤55ms WiFi latency.

## Functional Requirements

### Phase 7: iOS Companion App (Weeks 25–28)
- [ ] FR-7.1: Xcode project with OpenMirrorApp + BroadcastExtension targets
- [ ] FR-7.2: BroadcastUploadHandler implementing RPBroadcastSampleHandler
- [ ] FR-7.3: VideoToolbox H.264 encoding (VTCompressionSession, RealTime=true)
- [ ] FR-7.4: Darwin socket IPC (extension → main app frame relay)
- [ ] FR-7.5: NWListener QUIC server on port 7200 + Bonjour advertisement
- [ ] FR-7.6: CryptoKit encryption handshake (X25519 + ChaCha20-Poly1305)
- [ ] FR-7.7: Onboarding screen (Screen Recording explanation + demo animation)
- [ ] FR-7.8: Status screen (connection status, key fingerprint, bytes sent)
- [ ] FR-7.9: Desktop: mDNS caps=ios-ro parsing → "Read-only" badge in UI
- [ ] FR-7.10: Desktop: no control events sent for iOS devices (enforced in code)
- [ ] FR-7.11: Desktop: distinct iOS device icon, read-only badge, no keyboard/mouse capture
- [ ] FR-7.12: Cross-platform: iOS companion connects to macOS, Windows, Linux desktops

### Phase 8: iOS USB Transport (Weeks 29–32)
- [ ] FR-8.1: core/src/transport/usbmuxd.rs — usbmuxd protocol client (Rust)
- [ ] FR-8.2: iOS device enumeration via usbmuxd
- [ ] FR-8.3: Trust pairing handshake (plistd/lockdownd)
- [ ] FR-8.4: iproxy-equivalent port forwarding (desktop port → device port over USB)
- [ ] FR-8.5: Device change notifications (USB connect/disconnect)
- [ ] FR-8.6: Windows: bundled iproxy.exe + Apple Mobile Device Support detection
- [ ] FR-8.7: macOS: system usbmuxd (ships with Xcode) + fallback
- [ ] FR-8.8: Linux: depends on usbmuxd system package + install docs
- [ ] FR-8.9: Seamless USB↔WiFi handoff (prefer USB when both available)
- [ ] FR-8.10: Auto-fallback: USB disconnect → WiFi if available

### Phase 9: Audio + CLI (Weeks 33–36)
- [ ] FR-9.1: Android APK: AudioRecord with REMOTE_SUBMIX source (16-bit, 44.1kHz mono)
- [ ] FR-9.2: Opus encoding via libopus (JNI/Kotlin FFI)
- [ ] FR-9.3: Audio frame type added to wire protocol
- [ ] FR-9.4: Desktop: Opus decode (opus-rs) + playback (cpal)
- [ ] FR-9.5: Audio/video sync: presentation timestamps aligned, 20ms buffer
- [ ] FR-9.6: Audio mute toggle in session toolbar
- [ ] FR-9.7: CLI: openmirror devices, connect, input tap/swipe/key/text, screenshot, record, sessions list/export
- [ ] FR-9.8: CLI: --json flag for machine-readable output, --device flag
- [ ] FR-9.9: gRPC: proto/openmirror.proto service definition
- [ ] FR-9.10: gRPC: tonic server on localhost:50051 in server mode
- [ ] FR-9.11: gRPC: Python + JavaScript client examples

### Phase 10: Performance Optimization (Weeks 37–40)
- [ ] FR-10.1: End-to-end latency measurement (capture → encode → transmit → decrypt → decode → render)
- [ ] FR-10.2: Pipeline profiling: identify top 3 latency sources per transport
- [ ] FR-10.3: Android MediaCodec tuning (KEY_PRIORITY=realtime, KEY_LATENCY=0)
- [ ] FR-10.4: FFmpeg decoder tuning (AV_CODEC_FLAG2_FAST, thread_count=1)
- [ ] FR-10.5: QUIC tuning (disable pacing, initial cwnd=10)
- [ ] FR-10.6: wgpu PresentMode::Mailbox or Immediate
- [ ] FR-10.7: Frame queue backpressure (drop old frames, never block encode)
- [ ] FR-10.8: Benchmark suite (emulator + real device)
- [ ] FR-10.9: Target verification: USB P50 ≤ 15ms; WiFi LAN P50 ≤ 55ms

### Phase 11: Polish + Enterprise Preview (Weeks 41–44)
- [ ] FR-11.1: Onboarding flow (5-step guides for Android + iOS)
- [ ] FR-11.2: Empty states with illustrations and CTAs
- [ ] FR-11.3: Transition animations (150ms ease-out)
- [ ] FR-11.4: Accessibility audit (keyboard nav, screen reader, focus management)
- [ ] FR-11.5: Light mode implementation
- [ ] FR-11.6: System tray / menu bar "Connect last device" quick action
- [ ] FR-11.7: Session recording: openmirror record CLI + UI toggle → H.264 MP4 via FFmpeg muxer
- [ ] FR-11.8: Configurable output directory, file naming (openmirror-<device>-<timestamp>.mp4)
- [ ] FR-11.9: Documentation site (docs.openmirror.dev via GitHub Pages)
- [ ] FR-11.10: Video demo (90-second screen recording)
- [ ] FR-11.11: Wire Protocol v1.0 specification (stable, versioned)

### Phase 12: v1.0 Release (Weeks 45–48)
- [ ] FR-12.1: Code freeze (Week 45)
- [ ] FR-12.2: Full regression test suite on all platforms
- [ ] FR-12.3: v1.0.0 tag + GitHub Release
- [ ] FR-12.4: Signed + notarized binaries (macOS .dmg, Windows .msi, Linux .AppImage)
- [ ] FR-12.5: SHA256 checksums published
- [ ] FR-12.6: SBOM (Software Bill of Materials) generated
- [ ] FR-12.7: SECURITY.md with vulnerability disclosure process
- [ ] FR-12.8: CHANGELOG.md complete for v1.0
- [ ] FR-12.9: Blog post "Introducing OpenMirror v1.0"
- [ ] FR-12.10: Show HN + Reddit posts (r/selfhosted, r/androiddev, r/Privacy)
- [ ] FR-12.11: OpenMirror Cloud relay waitlist page
- [ ] FR-12.12: Sponsorship page (GitHub Sponsors + Open Collective)

## Non-Functional Requirements

### Performance
- [ ] NFR-1.1: USB latency P50 ≤ 15ms (capture to render)
- [ ] NFR-1.2: WiFi latency P50 ≤ 55ms (capture to render)
- [ ] NFR-1.3: Frame rate ≥ 30fps during normal use

### Security
- [ ] NFR-2.1: All frames encrypted with AEAD after handshake
- [ ] NFR-2.2: No plaintext transport mode
- [ ] NFR-2.3: Private keys stored in OS keychain only
- [ ] NFR-2.4: iOS read-only enforced in code (no control events sent)

### Compatibility
- [ ] NFR-3.1: Android 5.0+ (API 21+) support
- [ ] NFR-3.2: iOS 15+ (Network.framework QUIC requirement)
- [ ] NFR-3.3: macOS, Windows, Linux desktop support

## Acceptance Criteria

### iOS Mirroring
- [ ] AC-1: iOS device appears in desktop dashboard with "Read-only" badge
- [ ] AC-2: Start Screen Recording on iOS → mirror appears on desktop within 5s
- [ ] AC-3: All traffic encrypted (verifiable via packet capture)
- [ ] AC-4: iOS USB mode works on macOS, Windows, Linux
- [ ] AC-5: USB↔WiFi handoff seamless (no manual intervention)

### Audio
- [ ] AC-6: Android app audio plays through desktop speakers
- [ ] AC-7: Audio/video sync within 20ms
- [ ] AC-8: Mute toggle works without affecting video

### CLI & gRPC
- [ ] AC-9: openmirror devices lists USB + mDNS devices
- [ ] AC-10: openmirror input tap X Y registers tap on Android
- [ ] AC-11: openmirror screenshot saves PNG
- [ ] AC-12: gRPC server accepts connections on localhost:50051

### Performance
- [ ] AC-13: USB P50 latency ≤ 15ms (measured via benchmark suite)
- [ ] AC-14: WiFi P50 latency ≤ 55ms (measured via benchmark suite)

### Release
- [ ] AC-15: Signed binaries for macOS, Windows, Linux
- [ ] AC-16: SHA256 checksums published with release
- [ ] AC-17: SBOM generated and attached to release
- [ ] AC-18: All platforms: install → connect → mirror → control → disconnect without errors

## Out of Scope
- iOS interactive control (WDA path) — Year 2
- WAN relay server — Year 2
- Multi-device tiling — Year 2
- Enterprise fleet dashboard — Year 2
- Android TV / tablet-specific features — Year 2
- Bluetooth transport
- Cloud sync / sharing
- AI-generated captions or screen analysis

## Dependencies
- Xcode + Apple Developer ID (for iOS app + macOS signing)
- libimobiledevice / usbmuxd (for iOS USB transport)
- libopus (for Opus audio codec)
- cpal (cross-platform audio playback)
- tonic + prost (for gRPC)
- FFmpeg (for session recording muxer)
- Windows EV code signing certificate
- Sentry/Glitchtip for crash reporting (optional)

## Implementation Order
Sequential: Phase 7 → 8 → 9 → 10 → 11 → 12
