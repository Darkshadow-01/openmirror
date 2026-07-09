# Implementation Plan: Build Phases 1-6

## Track: build-phase6_20260708

## Phase 1: Fix Build Blocker & Verify Phase 3

- [x] Task 1.1: Resolve Specta build failure
    - [x] Attempt downgrade to specta rc.21 + specta-typescript 0.0.11
    - [x] If API mismatch: adjust tauri-specta integration code
    - [x] If still broken: wait for Rust 1.90 or use nightly channel
    - [x] Verify `cargo build -p openmirror-desktop` succeeds

- [x] Task 1.2: Verify wgpu render pipeline
    - [x] Test USB connection end-to-end
    - [x] Verify frames render on canvas
    - [x] Measure capture-to-render latency (38-91ms end-to-end, 7-34ms backend)

- [x] Task 1.3: Dashboard UI verification
    - [x] Verify device list populates
    - [x] Verify session management works
    - [x] Verify toolbar auto-hide and keyboard shortcuts

- [ ] Task: Conductor - User Manual Verification 'Phase 1'

## Phase 2: E2E Encryption Integration

- [x] Task 2.1: Integrate crypto into session handshake
    - [x] Desktop: X25519 keypair generation on session start
    - [x] Android: X25519 keypair generation (JCA X25519)
    - [x] Handshake frame exchange (raw pubkey over TCP)
    - [x] Shared secret computation (ECDH)

- [x] Task 2.2: Frame-level encryption
    - [x] HKDF-SHA256 session key derivation (enc_d2s, enc_s2d)
    - [x] ChaCha20-Poly1305 AEAD encrypt on send (Android)
    - [x] ChaCha20-Poly1305 AEAD decrypt on receive (Rust ring)
    - [x] Nonce from sequence number (replay protection)

- [ ] Task 2.3: Security UI
    - [ ] Compute SAS fingerprint: SHA256(desktop_pub || device_pub)
    - [ ] Display BIP39 6-word phrase in security panel
    - [ ] Fingerprint verification flow

- [ ] Task 2.4: Crypto tests
    - [ ] Unit tests for key exchange
    - [ ] Unit tests for AEAD encrypt/decrypt
    - [ ] Property-based tests for encryption correctness
    - [ ] Integration test: handshake + encrypted frame exchange

- [ ] Task: Conductor - User Manual Verification 'Phase 2'

## Phase 3: Interactive Control

- [x] Task 3.1: Touch input injection
    - [x] Desktop: mouse event → ControlEvent::Touch conversion
    - [x] Coordinate mapping: canvas coords → device screen coords
    - [x] Android: ADB input tap/swipe (INJECT_EVENTS is signature-level, ADB fallback)
    - [x] Handle letterbox offset in coordinate calculation
    - [x] Fix: use getRealMetrics for full screen including nav bar

- [x] Task 3.2: Keyboard input injection
    - [x] Desktop: keyboard event → ControlEvent::Key conversion
    - [x] Key code mapping (JS keycode → Android KeyEvent)
    - [x] Android: ADB input keyevent
    - [x] Focus management in Tauri (intercept browser defaults)

- [x] Task 3.3: Scroll input injection
    - [x] Desktop: scroll wheel → swipe gesture
    - [x] Android: ADB input swipe

- [ ] Task 3.4: Control tests
    - [ ] Unit tests for coordinate mapping
    - [ ] Integration test: tap on desktop → verify on Android
    - [ ] Integration test: keyboard input → verify on Android

- [ ] Task: Conductor - User Manual Verification 'Phase 3'

## Phase 4: Alpha Release Preparation

- [x] Task 4.1: Build signed binaries
    - [x] Linux: release binary built (`target/release/openmirror-desktop`, 6.5MB stripped)
    - [ ] macOS: codesign + notarize .dmg
    - [ ] Windows: sign .msi with certificate (or skip for alpha)

- [x] Task 4.2: Repository preparation
    - [x] License files (Apache-2.0 exists)
    - [x] CHANGELOG.md updated for v0.1.0-alpha
    - [x] README.md updated with install instructions and architecture

- [ ] Task 4.3: Device compatibility testing
    - [x] Test on Samsung S23 (Android 14) — working
    - [ ] Test on Pixel 7 (Android 14)
    - [ ] Document compatibility matrix

- [x] Task 4.4: Documentation
    - [x] Quick start guide (in README)
    - [x] Known issues list (in CHANGELOG)
    - [x] Contributing guidelines (CONTRIBUTING.md exists)

- [ ] Task: Conductor - User Manual Verification 'Phase 4'
