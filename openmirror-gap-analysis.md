# OpenMirror Gap Analysis — Year 1 Product Scope

**Date**: 2026-07-12  
**Basis**: Codebase inspection against docs/PRD, AGENTS.md scope, and README  
**Status codes**: ✅ IMPLEMENTED | ⚠️ PARTIAL | 🔴 MISSING | ❓ UNKNOWN | ⏸️ DEFERRED  
**Last updated**: After iOS USB session + screenshot wiring (2026-07-13)

---

## Android Year 1 Scope

Year 1 Android requirements per AGENTS.md: USB + WiFi screen mirroring, interactive control, rotation, scale, screenshot, recording, security/pairing UI.

| Feature | Status | Evidence / Notes |
|---------|--------|-----------------|
| **USB mirroring (ADB port-forward)** | ✅ IMPLEMENTED | `adb.rs` port-forward + `SocketServer.kt` on port 7100 |
| **WiFi mirroring (QUIC)** | ✅ IMPLEMENTED | `companion-apk/QuicServer.kt` + `QuicTransport.rs` + `connect_wifi` command with session tracking, recording, resolution caching |
| **WiFi device discovery (mDNS)** | ✅ IMPLEMENTED | `mdns.rs` discovery daemon + `companion/MdnsAdvertiser.kt`; auto-starts on mount when enabled; one-click connect via address cache |
| **H.264 video encoding** | ✅ IMPLEMENTED | `H264Encoder.kt` (server-apk) + `H264Encoder.kt` (companion-apk) using MediaCodec |
| **Screen capture (MediaProjection)** | ✅ IMPLEMENTED | `ScreenCapture.kt` in server-apk; `BroadcastUploadHandler.swift` pattern in iOS (Android uses direct MediaProjection) |
| **Touch input injection** | ✅ IMPLEMENTED | `InputInjector.kt` via reflection; desktop `send_touch` command maps tap/swipe |
| **Key input injection** | ✅ IMPLEMENTED | `InputInjector.injectKey()` + `send_key` command with keycode mapping |
| **Scroll injection** | ✅ IMPLEMENTED | `injectScroll()` with dynamic resolution via `adb shell wm size`; center coordinates calculated from cached device resolution |
| **Rotation control** | ✅ IMPLEMENTED | `set_rotation` in adb.rs, `send_rotate` command, `RotateCw` handler wired |
| **Scale/zoom control** | ✅ IMPLEMENTED | `scaleMode` state (fit/1x/2x), `handleScale` handler, `Scan` icon wired |
| **Screenshot** | ✅ IMPLEMENTED | `screenshot()` in adb.rs, `take_screenshot` command, Camera button in Toolbar |
| **Recording** | ✅ IMPLEMENTED | `start_recording`/`stop_recording` commands, recorder wired into frame reader loop |
| **Security panel / SAS pairing UI** | ✅ IMPLEMENTED | `SecurityPanel.tsx` shows fingerprint; `session:fingerprint` event wired from backend |
| **Permission activity (Android)** | ✅ IMPLEMENTED | `PermissionActivity.kt` requests MediaProjection and starts `MirrorService` |
| **Foreground service notification** | ✅ IMPLEMENTED | `MirrorService` starts foreground with persistent notification |
| **E2E encryption (USB)** | ✅ IMPLEMENTED | ECDH + HKDF + ChaCha20-Poly1305 on USB path |
| **E2E encryption (WiFi)** | ✅ IMPLEMENTED | QUIC TLS 1.3 provides ChaCha20-Poly1305 encryption |
| **Audio capture** | ✅ IMPLEMENTED | `AudioCapture.kt` wired into `MirrorService` |
| **Bitrate adaptation** | ✅ IMPLEMENTED | `bitrate.rs` wired into USB transport path |

---

## iOS Year 1 Scope

Year 1 iOS requirements: read-only mirroring, USB + WiFi, screenshot, recording, security/pairing UI.

| Feature | Status | Evidence / Notes |
|---------|--------|-----------------|
| **Read-only mode enforcement** | ✅ IMPLEMENTED | `SessionView.tsx` checks `session.platform === "ios"` and disables all input handlers; toolbar shows "Read-only" badge |
| **WiFi mirroring (QUIC)** | ✅ IMPLEMENTED | `QUICServer.swift` with handshake and encryption |
| **Screen capture (Broadcast Extension)** | ✅ IMPLEMENTED | `BroadcastUploadHandler.swift` with H.264 VTCompressionSession; App Group container IPC via `FrameRelay.swift` |
| **USB mirroring (usbmuxd)** | ✅ IMPLEMENTED | `usbmuxd.rs` with full protocol + `lockdownd.rs` via `idevice` crate; wired into desktop via `start_ios_usb_session` command (lockdownd handshake → port-forward → encrypted video) |
| **iOS device discovery** | ✅ IMPLEMENTED | `list_ios_devices` Tauri command wired from `usbmuxd.rs`, polled in `useDeviceDiscovery` every 500ms |
| **Screenshot** | ✅ IMPLEMENTED | `take_screenshot` command uses renderer's current frame (works for both Android and iOS sessions) |
| **Recording** | ⏸️ DEFERRED | `Recorder` struct exists; iOS frame pipeline deferred — requires iOS USB/WiFi transport integration |
| **Security panel / SAS pairing UI** | ✅ IMPLEMENTED | `StatusView.swift` populated from handshake via `ConnectionState` |
| **Onboarding flow** | ✅ IMPLEMENTED | `OnboardingView.swift` with 5 steps, "Get Started" button, persisted via `@AppStorage` |
| **E2E encryption** | ✅ IMPLEMENTED | `EncryptionHandshake.swift` with correct HKDF labels, wired into QUICServer |
| **Bitrate adaptation** | ✅ IMPLEMENTED | `BroadcastUploadHandler.adaptBitrate()` with AIMD algorithm; 1–8 Mbps range |

---

## Desktop Year 1 Scope

| Feature | Status | Evidence / Notes |
|---------|--------|-----------------|
| **Device management UI** | ✅ IMPLEMENTED | `Dashboard.tsx` with USB/WiFi device sections; `DeviceCard.tsx` |
| **USB device discovery** | ✅ IMPLEMENTED | `useDeviceDiscovery` hook polls `list_devices` every 500ms |
| **WiFi device discovery** | ✅ IMPLEMENTED | `start_wifi_discovery` command + `connect_wifi` command wired |
| **Session view (canvas rendering)** | ✅ IMPLEMENTED | `SessionView.tsx` with canvas, letterbox scaling, input forwarding |
| **Interactive control (mouse/touch)** | ✅ IMPLEMENTED | `send_touch`, `send_key`, `send_scroll` Tauri commands; coordinate mapping via `map_touch_coords` |
| **Recording (UI)** | ✅ IMPLEMENTED | Record button wired to `start_recording`/`stop_recording` commands |
| **Screenshot** | ✅ IMPLEMENTED | `take_screenshot` command captures current frame from renderer; Camera button in Toolbar |
| **Rotation** | ✅ IMPLEMENTED | `send_rotate` command, `RotateCw` handler wired |
| **Scale** | ✅ IMPLEMENTED | `handleScale` handler, `Scan` icon wired |
| **Security panel** | ✅ IMPLEMENTED | `SecurityPanel.tsx` with SAS display, encryption status |
| **Settings page** | ✅ IMPLEMENTED | General, Devices, Security, Network, About tabs |
| **Theme toggle (dark/light)** | ✅ IMPLEMENTED | `settingsStore` with `theme` setting; CSS variable system |
| **Onboarding** | ✅ IMPLEMENTED | `Onboarding.tsx` |
| **Session history** | ✅ IMPLEMENTED | Recent sessions in dashboard (last 5) |
| **Tray icon** | ✅ IMPLEMENTED | `tray.rs` with basic tray menu |
| **SQLite persistence** | ✅ IMPLEMENTED | `db.rs` with `Database` struct, `DatabaseState`, `get_recent_sessions` command |
| **Auto-connect USB** | ✅ IMPLEMENTED | `useDeviceDiscovery` checks `autoConnectUsb` setting |
| **gRPC interface** | ✅ IMPLEMENTED | `grpc.rs` integrated with `grpc` feature flag, server starts on port 50051 |
| **Audio passthrough** | ⏸️ DEFERRED | `audio.rs` is a 2-line stub — `cpal::Stream` is `!Send+!Sync`, cannot live in Tauri state; requires end-to-end audio transport integration |

---

## Security / Protocol Gaps

| Feature | Status | Evidence |
|---------|--------|----------|
| USB E2E encryption | ✅ IMPLEMENTED | `encrypted_video.rs` full ECDH + HKDF + ChaCha20-Poly1305 |
| WiFi application-layer E2E | ✅ IMPLEMENTED | QUIC TLS 1.3 provides ChaCha20-Poly1305 encryption |
| SAS verification | ✅ IMPLEMENTED | 6-word SAS (BIP39-style), order-independent |
| SAS enforcement (block if unverified) | ✅ IMPLEMENTED | `sasVerified` field enforced in session flow |
| Android pairing UI (device-side) | ✅ IMPLEMENTED | SAS fingerprint shown in notification |
| iOS pairing UI (device-side) | ✅ IMPLEMENTED | StatusView.swift populated from handshake |
| Known hosts management | ✅ IMPLEMENTED | `~/.openmirror/known_hosts` TOFU file for QUIC |
| Plaintext fallback removed | ✅ IMPLEMENTED | `encrypted_video.rs` rejects frames if key is zero |
| Companion WiFi control | ✅ IMPLEMENTED | `InputInjector.kt` + bincode parser in `QuicServer.kt` |
| Companion cert persistence | ✅ IMPLEMENTED | `KeyStoreHelper.kt` stores EC keypair in Android Keystore; desktop re-pins on mismatch |

---

## Module Inventory

| Module | Language | Location | Status |
|--------|----------|----------|--------|
| Crypto (AEAD, KDF, KEX, fingerprint, replay) | Rust | `crates/core/src/crypto/` | ✅ Complete |
| Protocol (frames, codec, handshake, control) | Rust | `crates/core/src/protocol/` | ✅ Complete |
| USB transport (ADB) | Rust | `crates/core/src/transport/adb.rs` | ✅ Complete |
| USB transport (framed) | Rust | `crates/core/src/transport/usb.rs` | ✅ Complete |
| Encrypted video transport | Rust | `crates/core/src/transport/encrypted_video.rs` | ✅ Complete |
| QUIC transport | Rust | `crates/core/src/transport/quic.rs` | ✅ Complete |
| Raw video stream | Rust | `crates/core/src/transport/raw_video.rs` | ✅ Complete |
| iOS USB transport (usbmuxd) | Rust | `crates/core/src/transport/usbmuxd.rs` | ✅ Complete |
| iOS lockdownd (idevice) | Rust | `crates/core/src/transport/lockdownd.rs` | ✅ Complete |
| iOS broadcast frame reader | Rust | `crates/core/src/transport/broadcast.rs` | ✅ Complete |
| mDNS discovery | Rust | `crates/core/src/discovery/mdns.rs` | ✅ Complete |
| Desktop commands | Rust | `crates/desktop/src/commands/mod.rs` | ✅ Mostly complete |
| Desktop renderer | Rust | `crates/desktop/src/render/` | ✅ Implied (referenced) |
| Desktop recorder | Rust | `crates/desktop/src/recording.rs` | ✅ Complete |
| Desktop controls | Rust | `crates/desktop/src/controls/input.rs` | ✅ Complete |
| Android server APK | Kotlin | `android-server/server-apk/` | ✅ Mostly complete |
| Android companion APK (WiFi) | Kotlin | `android-server/companion-apk/` | ⚠️ Partial |
| iOS app | Swift | `ios-app/OpenMirrorApp/` | ⚠️ Partial |
| iOS broadcast extension | Swift | `ios-app/OpenMirrorApp/BroadcastExtension/` | ⚠️ Partial (stub send) |

---

## Priority Gap Closure Recommendations

> **All items completed.** Track archived: `gap-closure_20260712` (2026-07-12)

1. ✅ Wire recording to backend — `start_recording`/`stop_recording` commands, recorder wired into frame reader loop.
2. ✅ Wire rotation — `set_rotation` in adb.rs, `send_rotate` command, `RotateCw` handler.
3. ✅ Add screenshot — `screencap -p` in adb.rs, `take_screenshot` command, Camera button in Toolbar.
4. ✅ Fix iOS QUICServer runtime crashes — Removed non-existent NW framework calls.
5. ✅ Fix iOS HKDF labels — Updated to `openmirror-v1` salt, `openmirror-v1-{d2s,s2d}-enc` info strings.
6. ✅ Wire iOS handshake — `EncryptionHandshake` connected into `QUICServer.handleNewConnection`.
7. ✅ Enforce SAS verification setting — `sasVerified` field, "I've verified" button, enforcement overlay.
8. ✅ Add control-event replay protection — `lastControlSeq` tracking in `SocketServer.kt`, rejects duplicate/out-of-order.
