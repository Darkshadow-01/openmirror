# Track: Complete Gap Analysis

## Overview

Complete all identified gaps in the OpenMirror codebase to bring Android, iOS, Desktop, and Security modules to full Year 1 feature completeness as specified in the PRD.

## Scope

All gaps identified in `openmirror-gap-analysis.md`:
- **25+ items** across Android (USB/WiFi), iOS (USB/WiFi/Security), Desktop (UI wiring), and Security (SAS enforcement)
- Priority order: P0 → P3
- All status types: MISSING (🔴), PARTIAL (⚠️), UNKNOWN (❓)

## Functional Requirements

### P0 — Critical (Must ship)
1. **Wire recording to backend** — `onRecordToggle` must invoke `start_recording` Tauri command
2. **Wire rotation** — Add `send_rotate` Tauri command + Android `InputInjector.injectRotation()`
3. **Add screenshot** — Desktop: capture canvas as PNG; Android: `adb shell screencap`
4. **Wire scroll injection** — Implement real `injectScroll()` in Android `InputInjector.kt`
5. **Wire auto-connect USB** — Desktop `useDeviceDiscovery` acts on `autoConnect` setting

### P1 — High
6. **Fix iOS QUICServer runtime crashes** — Remove non-existent API calls
7. **Fix iOS HKDF labels** — Match Rust `openmirror-v1` salt/info strings
8. **Wire iOS handshake** — Connect `EncryptionHandshake` into `QUICServer.handleNewConnection`
9. **Wire WiFi connect button** — Desktop WiFi `onConnect` must initiate QUIC connection
10. **Wire bitrate adaptation (USB)** — Connect `bitrate.rs` to USB transport path
11. **Wire audio capture** — Android: connect `AudioCapture.kt` to `MirrorService`

### P2 — Medium
12. **Enforce SAS verification setting** — Block frame display until user taps Verified
13. **Wire SQLite persistence** — Desktop reads/writes to local SQLite
14. **Wire iOS frame pipeline to recorder** — Desktop recorder receives iOS frames
15. **Wire iOS device discovery** — Desktop `useDeviceDiscovery` shows iOS USB devices
16. **Wire gRPC interface** — Desktop `grpc.rs` integrated into main/lib
17. **Wire scale/zoom control** — Desktop: add `send_scale` Tauri command + UI handler

### P3 — Low
18. **Android SAS display (device-side)** — Show key fingerprint during pairing
19. **iOS SAS display (device-side)** — Populate StatusView fingerprint fields
20. **Audio passthrough (desktop)** — Receive and play audio on desktop
21. **WiFi application-layer E2E** — Add ChaCha20-Poly1305 over QUIC TLS
22. **Control-event replay protection (Android)** — Add sequence validation

## Acceptance Criteria

- Each gap status changes from 🔴/⚠️/❓ → ✅
- Code compiles on all target platforms (Linux, macOS, Windows, Android, iOS)
- New code has unit tests where applicable
- No regressions in existing ✅ features
- Gap analysis updated to reflect new status

## Non-Functional Requirements

- Preserve E2E encryption in all session paths
- No cloud dependencies introduced
- Follow existing code style (small modules, explicit types, no premature abstraction)
- One task = one phase = one PR

## Out of Scope

- New features not in gap analysis
- Refactoring beyond what's needed to close gaps
- Performance optimization (separate track)
- Multi-device support (Year 2)
- iOS interactive control (Year 2)
- WAN relay (Year 2)
