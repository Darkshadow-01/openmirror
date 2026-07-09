# Phase 5: WiFi Transport — Implementation Plan

## Track: phase5-wifi-20260709

### Phase 5.1: Transport Abstraction
- [x] Define `Transport` trait in `crates/core/src/transport/mod.rs`
- [x] Implement `Transport` for existing `encrypted_video.rs` (USB/ADB)
- [x] Refactor `connect_and_split()` to return trait object
- [x] Verify USB still works with trait abstraction

### Phase 5.2: QUIC Transport
- [x] Add `quinn` + `rustls` + `rcgen` dependencies to workspace
- [x] Implement QUIC client in `crates/core/src/transport/quic.rs`
  - Self-signed TLS certificate generation
  - Stream 0: video (unidirectional, device→desktop)
  - Stream 1: control (unidirectional, desktop→device)
  - Stream 2: heartbeat + REMB feedback (bidirectional)
- [x] Implement `Transport` trait for QUIC client
- [ ] Unit tests for QUIC stream setup

### Phase 5.3: mDNS Discovery
- [x] Add `mdns-sd` dependency
- [x] Implement mDNS listener in `crates/core/src/discovery/mdns.rs`
  - Listen for `_openmirror._tcp.local`
  - Parse TXT records (version, pubkey_fp, caps)
  - Device appear/disappear callbacks
- [x] Desktop discovery daemon that updates device list
- [ ] "Add manually" fallback for IP:port entry

### Phase 5.4: Adaptive Bitrate
- [x] REMB-style feedback: measure decode latency + frame drops
- [x] Compute max bitrate estimate
- [x] Send bitrate hint on heartbeat stream every 500ms
- [ ] Display current bitrate in toolbar
- [ ] Settings: bitrate range (1-20 Mbps)

### Phase 5.5: Android Companion APK
- [x] New `android-companion/` project with Activity UI
- [x] Foreground service with MediaProjection
- [x] QUIC server (quic-jvm library)
- [x] NsdManager mDNS advertisement
- [ ] Settings: nickname, resolution, bitrate cap

### Phase 5.6: Integration & Testing
- [ ] End-to-end WiFi mirroring test
- [ ] Latency measurement: WiFi target ≤55ms P50
- [ ] Device compatibility test
- [ ] Documentation update

## Dependencies
- `quinn` 0.11 — QUIC implementation (Rust)
- `rustls` 0.23 — TLS for QUIC
- `rcgen` — self-signed certificate generation
- `mdns-sd` — mDNS service discovery (Rust)
- `net.luminis.quic:quic-jvm` — QUIC for Android (Kotlin)

## Success Criteria
- [ ] Desktop discovers Android device over WiFi via mDNS
- [ ] QUIC connection established with E2E encryption
- [ ] Video frames stream over WiFi
- [ ] Control events (touch/key/scroll) work over WiFi
- [ ] Adaptive bitrate adjusts based on network conditions
- [ ] P50 latency ≤55ms on clean LAN
