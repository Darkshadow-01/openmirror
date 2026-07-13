# OpenMirror Validation Checklist

**Date**: 2026-07-12  
**Basis**: Direct codebase inspection — all items derived from actual code, not assumptions.  
**Notation**: ✅ = testable from code evidence | ⚠️ = partial evidence | 🔴 = code missing | ❓ = unknown

---

## How to Use This Checklist

- Items marked **[MANUAL]** require a human tester with physical devices.
- Items marked **[MAESTRO]** have a corresponding Maestro YAML flow in `maestro/flows/`.
- Items marked **[CODE]** are verified by unit/integration tests or code inspection only.
- Items marked **[UNKNOWN]** lack sufficient code evidence to determine expected behavior.

---

## Section 1: Desktop App — Device Management

### 1.1 USB Device Detection

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D1.1.1 | App shows "Connected USB" section when ADB device plugged in | [MAESTRO] android_usb_device_detection.yaml | DeviceCard appears under "Connected USB" heading | ✅ |
| D1.1.2 | App shows device serial in DeviceCard | [MAESTRO] android_usb_device_detection.yaml | Serial string visible in card | ✅ |
| D1.1.3 | App shows "Plug in a device" empty state when no USB devices | [MANUAL] | EmptyState component renders with ADB instructions | ✅ |
| D1.1.4 | ADB error message shown when adb server not running | [MANUAL] | Error message in EmptyState description | ✅ |
| D1.1.5 | Device polling refreshes every ~500ms | [CODE] `useDeviceDiscovery.ts` | New devices appear within 1 second | ✅ |

### 1.2 WiFi Device Discovery

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D1.2.1 | WiFi devices appear in "On This Network" section after companion APK starts | [MANUAL] | DeviceCard under WiFi section | ⚠️ |
| D1.2.2 | WiFi connect button triggers connection | [MANUAL] | Navigates to session view | ✅ |
| D1.2.3 | Lost WiFi device removed from list | [MANUAL] | DeviceCard disappears on mDNS loss event | ⚠️ |

### 1.3 Recent Sessions

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D1.3.1 | Recent sessions section shows up to 5 past sessions | [MAESTRO] desktop_dashboard.yaml | Session entries with device name + timestamp | ✅ |
| D1.3.2 | Sessions persisted across app restart | [UNKNOWN] | Zustand persist middleware assumed | ❓ |

---

## Section 2: Desktop App — Session View (Android USB)

### 2.1 Connection

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.1.1 | Clicking DeviceCard navigates to SessionView | [MAESTRO] android_usb_connect.yaml | Route changes to /session/:id | ✅ |
| D2.1.2 | "Connecting to device…" shown before first frame | [MAESTRO] android_usb_connect.yaml | Loading overlay visible | ✅ |
| D2.1.3 | Canvas renders video frames after connection | [MANUAL] | Black canvas fills with mirrored screen content | ✅ |
| D2.1.4 | Connection retries automatically on failure | [CODE] `SessionView.tsx` retry loop | Error overlay shows, retries every 2s | ✅ |
| D2.1.5 | "Grant screen recording" instruction shown | [MANUAL] | Instruction text in connecting overlay | ✅ |

### 2.2 Toolbar Interaction

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.2.1 | Toolbar auto-hides after 3 seconds | [MAESTRO] desktop_toolbar.yaml | Toolbar opacity transitions to 0 | ✅ |
| D2.2.2 | Mouse movement shows toolbar | [MAESTRO] desktop_toolbar.yaml | Toolbar opacity 100 on mousemove | ✅ |
| D2.2.3 | Device name shown in toolbar | [MAESTRO] desktop_toolbar.yaml | session.deviceName text visible | ✅ |
| D2.2.4 | Transport badge (USB/WIFI) shown | [MANUAL] | Badge text = "USB" or "WIFI" | ✅ |
| D2.2.5 | Elapsed session timer counts up | [MANUAL] | Time string increments each second | ✅ |
| D2.2.6 | iOS sessions show "Read-only" badge | [MAESTRO] ios_session_view.yaml | Yellow badge visible for iOS platform | ✅ |

### 2.3 Interactive Control (Android only)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.3.1 | Click on canvas sends tap to Android | [MANUAL] | App on phone responds to tap | ✅ |
| D2.3.2 | Click-drag sends swipe to Android | [MANUAL] | Android scrolls or swipes | ✅ |
| D2.3.3 | Scroll wheel sends scroll to Android | [MANUAL] | Android scrolls via swipe substitute; center calculated from cached device resolution | ✅ |
| D2.3.4 | Key press forwarded to Android | [MANUAL] | Character appears in focused text field | ✅ |
| D2.3.5 | iOS sessions block all input events | [MAESTRO] ios_readonly_guard.yaml | No touch/key events dispatched | ✅ |
| D2.3.6 | Touchscreen laptop touch events forwarded | [MANUAL] | Multi-touch handled via handleTouchStart/Move/End | ✅ |
| D2.3.7 | Scroll on touchpad does not trigger spurious tap | [MANUAL] | scrolledSinceDown guard prevents tap on wheel+mouseup | ✅ |

### 2.4 Recording (UI state)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.4.1 | Record button shows video-camera icon | [MAESTRO] desktop_recording.yaml | Video icon in toolbar | ✅ |
| D2.4.2 | Clicking record button toggles isRecording state | [MAESTRO] desktop_recording.yaml | Icon changes to VideoOff, REC badge appears | ⚠️ (UI only) |
| D2.4.3 | REC badge visible in top-right during recording | [MAESTRO] desktop_recording.yaml | Red pulsing REC badge | ⚠️ (UI only) |
| D2.4.4 | Backend actually writes MP4 file | [MANUAL] | `Recorder.start()` calls ffmpeg, file created | 🔴 (not wired) |

### 2.5 Security Panel

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.5.1 | Shield icon in toolbar opens security panel | [MAESTRO] desktop_security_panel.yaml | SecurityPanel overlay appears | ✅ |
| D2.5.2 | Security panel shows encryption status | [MAESTRO] desktop_security_panel.yaml | "Encrypted Session" or "Not Encrypted" | ✅ |
| D2.5.3 | SAS fingerprint shown after handshake | [MANUAL] | 12-char hex in mono font, 3-char groups | ✅ |
| D2.5.4 | Closing panel removes overlay | [MAESTRO] desktop_security_panel.yaml | X button closes overlay | ✅ |
| D2.5.5 | "ChaCha20-Poly1305 • X25519 • HKDF-SHA256" shown | [MAESTRO] desktop_security_panel.yaml | Crypto details text | ✅ |

### 2.6 Disconnect

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D2.6.1 | Disconnect button navigates to dashboard | [MAESTRO] android_usb_connect.yaml | Returns to /dashboard | ✅ |
| D2.6.2 | Ctrl+W shows disconnect confirmation | [MANUAL] | confirm() dialog appears | ✅ |
| D2.6.3 | F11 toggles fullscreen | [MANUAL] | Browser enters/exits fullscreen | ✅ |
| D2.6.4 | Session added to recent sessions on disconnect | [MANUAL] | addRecentSession called with disconnected state | ✅ |

---

## Section 3: Desktop App — Settings

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| D3.1 | Settings page has 5 tabs (General, Devices, Security, Network, About) | [MAESTRO] desktop_settings.yaml | All tab triggers visible | ✅ |
| D3.2 | Dark mode toggle changes theme | [MAESTRO] desktop_settings.yaml | Theme CSS variables change | ✅ |
| D3.3 | "Require SAS verification" toggle saves setting | [MANUAL] | settingsStore.requireSasVerification updated | ✅ |
| D3.4 | WiFi discovery toggle | [MANUAL] | settingsStore.wifiDiscoveryEnabled updated | ✅ |
| D3.5 | About tab shows version 0.1.0 | [MAESTRO] desktop_settings.yaml | Version string visible | ✅ |

---

## Section 4: Android Year 1 — Server APK (USB Path)

### 4.1 Permission / Launch Flow

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| A4.1.1 | Desktop launches PermissionActivity via ADB | [MANUAL] | MediaProjection dialog appears on phone | ✅ |
| A4.1.2 | Granting permission starts MirrorService foreground | [MANUAL] | "Screen mirroring active" notification appears | ✅ |
| A4.1.3 | Denying permission stops service | [MANUAL] | Notification disappears | ✅ |
| A4.1.4 | Service persists in background (START_STICKY) | [MANUAL] | Service survives screen-off | ✅ |
| A4.1.5 | APK auto-installed if not present | [CODE] `adb.deploy_and_launch()` | adb install runs only if `pm path` returns nothing | ✅ |

### 4.2 Screen Capture and Encoding

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| A4.2.1 | H.264 frames sent over TCP port 7100 | [MANUAL] | Desktop renders video within 2s of permission grant | ✅ |
| A4.2.2 | Keyframe sent on desktop reconnect | [CODE] `MirrorService.sock.onConnected` | First frame after connect is I-frame | ✅ |
| A4.2.3 | Frame dimensions match device screen (scaled) | [MANUAL] | Canvas aspect ratio matches phone | ✅ |
| A4.2.4 | Service stops on desktop disconnect | [CODE] `MirrorService.sock.onDisconnected` | Notification disappears | ✅ |

### 4.3 Input Injection

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| A4.3.1 | Tap from desktop triggers tap on Android | [MANUAL] | App responds to click | ✅ |
| A4.3.2 | Swipe from desktop triggers swipe on Android | [MANUAL] | Lists scroll, pages turn | ✅ |
| A4.3.3 | Key press from desktop types in focused field | [MANUAL] | Text appears | ✅ |
| A4.3.4 | Scroll input stub (no native scroll injection) | [CODE] `InputInjector.injectScroll()` | Log "stub" — no action | ⚠️ |
| A4.3.5 | Input injection requires INJECT_EVENTS permission or root | [MANUAL] | If not rooted, reflection may silently fail | ⚠️ |

### 4.4 Encryption (USB)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| A4.4.1 | ECDH handshake completes | [CODE] `SocketServer.performHandshake()` | Log "Handshake complete (with control key)" | ✅ |
| A4.4.2 | Video frames encrypted before sending | [CODE] `SocketServer.encryptIfNeeded()` | Non-null sessionKey → ChaCha20-Poly1305 applied | ✅ |
| A4.4.3 | Control events decrypted correctly | [CODE] `handleControlFrame()` | Cipher.doFinal succeeds; event dispatched | ✅ |
| A4.4.4 | Handshake fails gracefully on API < 28 | [CODE] `performHandshake()` SDK check | Returns false, socket closed | ✅ |

---

## Section 5: Android Year 1 — Companion APK (WiFi Path)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| A5.1 | Companion app shows "Start Mirroring" button | [MANUAL] | MainActivity has toggle button | ✅ |
| A5.2 | MediaProjection grant starts QUIC server on port 7200 | [MANUAL] | QUIC server log: "started on port 7200" | ✅ |
| A5.3 | mDNS service advertised as `_openmirror._tcp` | [MANUAL] | Desktop discovers device in WiFi section | ⚠️ |
| A5.4 | H.264 frames sent over QUIC stream | [MANUAL] | Desktop connects and renders video | ⚠️ |
| A5.5 | Scale capped at 720p max, even dimensions | [CODE] `MirrorService.startMirror()` | Encoder width/height ≤ 1280, both even | ✅ |
| A5.6 | Control events dispatched to InputInjector | [CODE] `QuicServer.handleControlEvent()` | Touch/Key/Scroll events injected via InputInjector | ✅ |
| A5.7 | Companion keypair persists across restarts | [CODE] `KeyStoreHelper.loadOrGenerate()` | Same cert served on each restart | ✅ |
| A5.8 | Desktop reconnects after companion restart without user action | [MANUAL] | Certificate re-pinned automatically, no error shown | ✅ |

---

## Section 6: iOS Year 1 — App

### 6.1 Onboarding

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| iOS6.1.1 | First launch shows OnboardingView | [MAESTRO] ios_onboarding.yaml | 5-step onboarding visible | ✅ |
| iOS6.1.2 | "Next" advances to next step | [MAESTRO] ios_onboarding.yaml | currentStep increments | ✅ |
| iOS6.1.3 | "Back" on step > 0 decrements step | [MAESTRO] ios_onboarding.yaml | Step decrements | ✅ |
| iOS6.1.4 | "Get Started" on final step completes onboarding | [MAESTRO] ios_onboarding.yaml | hasCompletedOnboarding = true, view dismissed | ✅ |
| iOS6.1.5 | App does not show onboarding after completion | [MANUAL] | StatusView shows on second launch | ✅ |

### 6.2 Status View

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| iOS6.2.1 | Status shows "Disconnected" red dot by default | [MAESTRO] ios_status_view.yaml | Red circle visible | ✅ |
| iOS6.2.2 | "Fingerprint" row shows "Not connected" when disconnected | [MAESTRO] ios_status_view.yaml | "Not connected" text | ✅ |
| iOS6.2.3 | "Encryption" row shows "ChaCha20-Poly1305" in green | [MAESTRO] ios_status_view.yaml | Green text | ✅ |
| iOS6.2.4 | "Disconnect" button resets state | [MANUAL] | isConnected → false, fingerprint cleared | ✅ |
| iOS6.2.5 | "How to Start" opens help drawer | [MAESTRO] ios_status_view.yaml | Sheet presents with setup steps | ✅ |

### 6.3 Screen Recording (Broadcast Extension)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| iOS6.3.1 | Broadcast extension starts on Screen Recording → OpenMirror | [MANUAL] | `broadcastStarted` callback fires | ⚠️ |
| iOS6.3.2 | H.264 compression session created on first frame | [CODE] `BroadcastUploadHandler.resetCompressionSession()` | Log "QUIC Server listening" + frame processing | ⚠️ |
| iOS6.3.3 | Bitrate adapts up when encode is fast | [CODE] `adaptBitrate()` | Bitrate increases toward 8 Mbps | ✅ |
| iOS6.3.4 | Bitrate adapts down when encode is slow | [CODE] `adaptBitrate()` | Bitrate halves toward 1 Mbps | ✅ |
| iOS6.3.5 | Darwin socket sends H.264 to main app (not wired end-to-end) | [CODE] `sendH264Frame()` | Bytes sent to PID-specific socket | ⚠️ |

### 6.4 Read-Only Mode (Desktop enforcement)

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| iOS6.4.1 | iOS session in desktop shows "Read-only" badge | [MAESTRO] ios_session_view.yaml | Yellow badge in toolbar | ✅ |
| iOS6.4.2 | Mouse click on iOS canvas sends no control event | [MAESTRO] ios_readonly_guard.yaml | `handleMouseDown` returns early | ✅ |
| iOS6.4.3 | Key press on iOS canvas sends no control event | [MAESTRO] ios_readonly_guard.yaml | `handleKeyDown` returns early | ✅ |
| iOS6.4.4 | Scroll on iOS canvas sends no control event | [MAESTRO] ios_readonly_guard.yaml | `handleWheel` returns early | ✅ |

---

## Section 7: Security / Pairing

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| S7.1 | ECDH handshake produces unique session key per connection | [CODE] `session/handshake.rs` | New KeyPair generated per `HandshakeState::new()` | ✅ |
| S7.2 | SAS fingerprint is order-independent | [CODE] `crypto_tests.rs::test_combined_fingerprint_symmetry` | Both peers compute same SAS | ✅ |
| S7.3 | Wrong key fails decryption | [CODE] `crypto_tests.rs::test_wrong_key_fails_decryption` | `decrypt()` returns Err | ✅ |
| S7.4 | Tampered AAD fails decryption | [CODE] `crypto_tests.rs::test_wrong_aad_fails_decryption` | `decrypt()` returns Err | ✅ |
| S7.5 | Replay detection rejects old sequence numbers | [CODE] `crypto_tests.rs::test_replay_protection_rejects_old` | `check_and_advance()` returns Err | ✅ |
| S7.6 | QUIC cert pin stored on first connect | [CODE] `quic.rs::save_pinned_cert()` | `~/.openmirror/known_hosts` written | ✅ |
| S7.7 | QUIC cert pin mismatch → re-pin and accept | [CODE] `PinnedCertVerifier::verify_server_cert()` | Warn logged, `known_hosts` updated, connection accepted | ✅ |
| S7.8 | SAS enforced before session start (if setting enabled) | [CODE] `SessionView.tsx` SAS overlay | Overlay blocks frames until user verifies | ✅ |
| S7.9 | Session key zeroized on session end | [CODE] `EncryptionKey::drop()` | `zeroize()` called | ✅ |
| S7.10 | Private keys never logged | [CODE] grep for log statements | No private key bytes in any log call | ✅ |

---

## Section 8: Negative / Edge Cases

| ID | Test | Method | Expected | Status |
|----|------|--------|----------|--------|
| N8.1 | App handles ADB server not running | [MANUAL] | Error shown in EmptyState | ✅ |
| N8.2 | Frame too large rejected | [CODE] `encrypted_video.rs::MAX_FRAME_SIZE` | Err("frame too large") | ✅ |
| N8.3 | Invalid public key length rejected during handshake | [CODE] `crypto_tests.rs::test_invalid_key_rejected` | `process_hello()` returns Err | ✅ |
| N8.4 | Device disconnected mid-session ends reader task | [CODE] `read_frame()` EOF handling | Task exits, SESSION_ACTIVE cleared | ✅ |
| N8.5 | Multiple simultaneous sessions blocked | [CODE] `SESSION_ACTIVE` AtomicBool | Second `start_raw_session` returns Ok early | ✅ |
| N8.6 | 120-second connect timeout respected | [CODE] `start_raw_session` deadline logic | Returns Err with timeout message | ✅ |
| N8.7 | Exponential backoff on connect failure | [CODE] `commands/mod.rs::test_backoff_calculation` | 1s, 2s, 4s, 4s... | ✅ |
