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

- [x] Task: Conductor - User Manual Verification 'Phase 1'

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

- [x] Task 2.3: Security UI
    - [x] Compute SAS fingerprint: SHA256(desktop_pub || device_pub)
    - [x] Display SAS fingerprint in security panel (hex format)
    - [x] Fingerprint verification flow

- [x] Task 2.4: Crypto tests
    - [x] Unit tests for key exchange
    - [x] Unit tests for AEAD encrypt/decrypt
    - [x] Property-based tests for encryption correctness
    - [x] Integration test: handshake + encrypted frame exchange

- [x] Task: Conductor - User Manual Verification 'Phase 2'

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

- [x] Task 3.4: Control tests
    - [x] Unit tests for coordinate mapping
    - [x] Unit tests for keycode mapping
    - [x] Property-based tests

- [x] Task: Conductor - User Manual Verification 'Phase 3'

## Phase 4: Alpha Release Preparation

- [x] Task 4.1: Build signed binaries
    - [x] Linux: release binary built (`target/release/openmirror-desktop`, 6.5MB stripped)
    - [~] macOS: codesign + notarize .dmg (deferred — no Developer ID)
    - [~] Windows: sign .msi with certificate (deferred — no EV cert)

- [x] Task 4.2: Repository preparation
    - [x] License files (Apache-2.0 exists)
    - [x] CHANGELOG.md updated for v0.1.0-alpha
    - [x] README.md updated with install instructions and architecture

- [~] Task 4.3: Device compatibility testing
    - [x] Test on Samsung S23 (Android 14) — working
    - [~] Test on Pixel 7 (Android 14) — skipped for alpha
    - [x] Document compatibility matrix (docs/compatibility.md)

- [x] Task 4.4: Documentation
    - [x] Quick start guide (in README)
    - [x] Known issues list (in CHANGELOG)
    - [x] Contributing guidelines (CONTRIBUTING.md exists)

- [x] Task: Conductor - User Manual Verification 'Phase 4'
