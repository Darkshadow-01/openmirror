# Gap Closure Implementation Plan

## Phase 1: P0 Critical — Desktop Wiring (Week 1)

- [ ] Wire recording to backend
    - [ ] Add `start_recording` Tauri command in `commands/mod.rs`
    - [ ] Add `stop_recording` Tauri command
    - [ ] Wire `onRecordToggle` in `SessionView.tsx` to invoke command
    - [ ] Verify: record button starts/stops recording, MP4 output created
- [ ] Wire rotation
    - [ ] Add `send_rotate` Tauri command in `commands/mod.rs`
    - [ ] Implement `InputInjector.injectRotation()` in Android `InputInjector.kt`
    - [ ] Wire `RotateCw` icon handler in `SessionView.tsx`
    - [ ] Verify: clicking rotate icon rotates device screen 90°
- [ ] Add screenshot
    - [ ] Add `take_screenshot` Tauri command (captures canvas as PNG)
    - [ ] Add Android `screencap` command via ADB for device screenshot
    - [ ] Add screenshot button to toolbar in `SessionView.tsx`
    - [ ] Verify: screenshot saves PNG to specified path
- [ ] Wire scroll injection
    - [ ] Implement real `injectScroll()` in Android `InputInjector.kt` (replace stub)
    - [ ] Wire desktop `send_scroll` to use proper scroll events (not swipe workaround)
    - [ ] Verify: scroll wheel on desktop scrolls device content
- [ ] Wire auto-connect USB
    - [ ] Modify `useDeviceDiscovery` to check `autoConnect` setting
    - [ ] Auto-connect to first known USB device when setting enabled
    - [ ] Verify: plug in known device → auto-connects without user action
- [ ] Conductor - User Manual Verification 'Phase 1' (Protocol in workflow.md)

## Phase 2: P1 High — iOS Fixes + WiFi Wiring (Week 2)

- [ ] Fix iOS QUICServer runtime crashes
    - [ ] Audit `QUICServer.swift` for non-existent API calls
    - [ ] Remove/replace invalid NW framework calls
    - [ ] Verify: iOS app launches without crash, QUIC listener starts
- [ ] Fix iOS HKDF labels
    - [ ] Update `EncryptionHandshake.swift` to use correct salt `"openmirror-v1"`
    - [ ] Update info strings to match Rust: `"openmirror-v1-d2s-enc"` and `"openmirror-v1-s2d-enc"`
    - [ ] Verify: iOS ↔ Desktop handshake produces matching session keys
- [ ] Wire iOS handshake
    - [ ] Connect `EncryptionHandshake` into `QUICServer.handleNewConnection`
    - [ ] Call handshake after QUIC connection established
    - [ ] Verify: iOS session shows encrypted connection in desktop Security panel
- [ ] Wire WiFi connect button
    - [ ] Implement `onConnect` handler in Desktop WiFi device card
    - [ ] Initiate QUIC connection to device IP:port
    - [ ] Verify: clicking WiFi device card "Connect" starts session
- [ ] Wire bitrate adaptation (USB)
    - [ ] Connect `bitrate.rs` to USB transport path
    - [ ] Send bitrate hints to Android server over USB socket
    - [ ] Verify: bitrate adapts under load on USB path
- [ ] Wire audio capture
    - [ ] Connect `AudioCapture.kt` to `MirrorService` in Android server
    - [ ] Add audio frame type to wire protocol
    - [ ] Verify: audio frames captured during session (no playback yet)
- [ ] Conductor - User Manual Verification 'Phase 2' (Protocol in workflow.md)

## Phase 3: P2 Medium — Security + Persistence (Week 3)

- [ ] Enforce SAS verification setting
    - [ ] Add SAS verification gate in session flow
    - [ ] Block frame display until user taps "Verified" if setting enabled
    - [ ] Verify: with setting ON, frames don't render until SAS confirmed
- [ ] Wire SQLite persistence
    - [ ] Implement SQLite read/write in desktop commands
    - [ ] Persist device registry, session history, settings
    - [ ] Verify: app restarts retain device list and session history
- [ ] Wire iOS frame pipeline to recorder
    - [ ] Connect iOS frame stream to desktop `Recorder` struct
    - [ ] Verify: iOS sessions can be recorded to MP4
- [ ] Wire iOS device discovery
    - [ ] Connect `usbmuxd.rs` `list_devices()` to desktop `useDeviceDiscovery`
    - [ ] Show iOS USB devices in dashboard
    - [ ] Verify: iOS device appears in USB devices panel when plugged in
- [ ] Wire gRPC interface
    - [ ] Integrate `grpc.rs` into desktop `lib.rs` / `main.rs`
    - [ ] Start gRPC server when `--grpc` flag passed
    - [ ] Verify: gRPC server responds on localhost:50051
- [ ] Wire scale/zoom control
    - [ ] Add `send_scale` Tauri command
    - [ ] Implement scale modes: Fit, 1x, 2x
    - [ ] Wire `Scan` icon handler in `SessionView.tsx`
    - [ ] Verify: scale toggle changes zoom level correctly
- [ ] Conductor - User Manual Verification 'Phase 3' (Protocol in workflow.md)

## Phase 4: P3 Low — Hardening (Week 4)

- [ ] Android SAS display (device-side)
    - [ ] Show key fingerprint in Android server notification during pairing
    - [ ] Verify: Android displays SAS during first connection
- [ ] iOS SAS display (device-side)
    - [ ] Populate `StatusView.swift` fingerprint fields from handshake
    - [ ] Verify: iOS app shows key fingerprint after connection
- [ ] Audio passthrough (desktop)
    - [ ] Implement Opus decode in desktop
    - [ ] Implement audio playback via `cpal`
    - [ ] Add audio mute toggle to toolbar
    - [ ] Verify: device audio plays on desktop
- [ ] WiFi application-layer E2E
    - [ ] Add ChaCha20-Poly1305 encryption over QUIC TLS
    - [ ] Wire into QUIC transport path
    - [ ] Verify: WiFi sessions have application-layer encryption
- [ ] Control-event replay protection (Android)
    - [ ] Add sequence number validation in Android server
    - [ ] Reject duplicate/out-of-order control events
    - [ ] Verify: replay attacks are rejected
- [ ] Update gap analysis
    - [ ] Update `openmirror-gap-analysis.md` status codes
    - [ ] Mark all completed gaps as ✅ IMPLEMENTED
- [ ] Conductor - User Manual Verification 'Phase 4' (Protocol in workflow.md)

## Acceptance Criteria

- All 22 gaps closed (status → ✅)
- Code compiles on Linux, macOS, Windows, Android, iOS
- Unit tests pass for new code
- No regressions in existing features
- Gap analysis document updated

## Out of Scope

- New features beyond gap analysis
- Performance optimization
- Multi-device support
- iOS interactive control
- WAN relay
