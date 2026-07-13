# Specification: WiFi Mirroring Integration Fix

## Overview

Android WiFi mirroring and mDNS discovery have all core components implemented (QUIC transport, mDNS daemon, companion APK) but the desktop integration is broken. The `connect_wifi` command has a parameter mismatch with the frontend, doesn't track sessions, and WiFi discovery isn't auto-started. This track fixes these integration gaps to make WiFi mirroring work end-to-end.

## Functional Requirements

### FR-1: Fix `connect_wifi` parameter mismatch
- **Current:** `connect_wifi(addr: String)` — expects raw IP:port
- **Required:** `connect_wifi(serial: String)` — accepts device serial, resolves address from mDNS cache
- The frontend calls `invoke("connect_wifi", { serial })` but the command expects `addr`
- Must maintain a cache of discovered WiFi device addresses (serial → addr mapping)

### FR-2: Session state tracking for WiFi
- `connect_wifi` must set `SessionState` (active session ID, device serial, platform, transport)
- Must emit `session:started` event on connection
- Must clean up session state on disconnect
- Must record session to database on completion

### FR-3: Auto-start WiFi discovery
- `useDeviceDiscovery` hook should call `start_wifi_discovery` on mount when WiFi discovery is enabled in settings
- Should stop discovery on unmount
- Currently discovery only starts if user manually toggles in Settings

### FR-4: SAS fingerprint emission during WiFi session
- `connect_wifi` must emit `session:fingerprint` event with SAS words
- WiFi QUIC connections use TLS 1.3 cert pinning, not ECDH — but the SAS display should still show the pinned cert fingerprint for user verification

### FR-5: Recording integration
- `connect_wifi` must call `write_frame_to_recorder` in the frame reader loop
- Must wire `RecordingState` into the WiFi session

### FR-6: Device resolution caching
- `connect_wifi` should query device resolution (or infer from first frame dimensions)
- Store in `SessionState` for input coordinate mapping

## Non-Functional Requirements

- No new dependencies — reuse existing `mdns-sd`, `quinn`, `serde`
- No protocol changes — QUIC stream format stays the same
- Follow existing code patterns from `start_raw_session` and `start_ios_usb_session`
- All changes in Rust desktop crate and TypeScript frontend

## Acceptance Criteria

1. `cargo check --workspace` passes
2. `cargo test -p openmirror-core` passes
3. Frontend `connect_wifi({ serial })` call succeeds
4. WiFi session appears in session state and recent sessions
5. WiFi discovery starts automatically when enabled in settings
6. SAS fingerprint shows during WiFi session
7. Recording works during WiFi session

## Out of Scope

- Android companion APK changes (already works)
- QUIC protocol changes
- WiFi reconnection logic (separate track)
- Adaptive bitrate UI (separate track)
