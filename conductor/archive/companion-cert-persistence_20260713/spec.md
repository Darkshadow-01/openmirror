# Track: Companion Cert Persistence

## Overview

The companion APK currently generates a new EC keypair on every restart (`QuicServer.kt:29-33`). This invalidates the desktop's TOFU (Trust On First Use) certificate pin stored in `~/.openmirror/known_hosts`, forcing users to re-accept the certificate fingerprint on every companion restart.

This track persists the keypair in Android Keystore so the certificate remains stable across app restarts, and adds desktop-side re-pinning for the rare case when the cert legitimately changes.

## Functional Requirements

### FR-1: Keystore Persistence (Companion APK)
- Store EC P-256 keypair in Android Keystore with alias `openmirror-companion-key`
- On startup, check if keypair exists in Keystore; if yes, load it; if no, generate and store it
- Generate self-signed cert using the loaded/persisted key
- Delete existing keypair via a debug action (for development/testing)

### FR-2: Desktop Re-Pinning
- When a certificate pin mismatch is detected, do NOT reject the connection outright
- Instead, log a warning, update the pinned fingerprint in `known_hosts`, and accept the connection
- This handles the edge case where a keypair is lost (e.g., app data cleared, Keystore corruption)

### FR-3: Migration
- Existing users with stale pins will be automatically re-pinned on next WiFi connection
- No user intervention required — the re-pin is transparent

## Non-Functional Requirements

### NFR-1: Security
- Private key must never leave Android Keystore
- No plaintext export of key material
- Keystore-backed keys are hardware-backed on supported devices (TEE/StrongBox)

### NFR-2: Compatibility
- Android API 23+ (Android 6.0) required for `AndroidKeyStore` provider
- API 21-22 fallback: generate and log a warning (no persistence)

## Acceptance Criteria

- [ ] Companion APK generates keypair once and persists it across restarts
- [ ] Desktop successfully connects to companion across multiple restarts without re-pinning
- [ ] Desktop handles cert change gracefully (re-pin + warn, not reject)
- [ ] Unit test verifies Keystore load/store round-trip
- [ ] Integration test: start companion, connect desktop, restart companion, reconnect without user action

## Out of Scope

- Hardware attestation (requires device integrity check)
- Key backup/restore across devices
- Multi-device key management
