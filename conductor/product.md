# Product Definition: OpenMirror

## Initial Concept
Open-source, end-to-end encrypted, cross-platform screen mirroring and control platform.

---

## 1. Vision & Mission

**Vision:** The definitive open-source, E2E encrypted, cross-platform screen mirroring and control platform — one tool that connects any mobile device to any desktop with the quality of Apple's native experience, the trust of zero-knowledge encryption, and the openness of a community-first project.

**Mission:** Replace fragmented, privacy-hostile screen mirroring tools with a unified, auditable, low-latency solution that works across Android, iOS, and all major desktop operating systems.

---

## 2. Target Users & Personas

### Primary Users

**Mobile Developers (Alex)**
- Android/iOS developers who need to mirror physical devices during coding and demo sessions
- Stack: macOS + Linux CI, Android Studio, Xcode
- Pain: Two separate tools, no iOS on Linux, no encryption

**QA/Automation Engineers (Sofia)**
- QA leads needing scriptable device control for test pipelines
- Stack: Windows, Appium, physical device farms
- Pain: TeamViewer costs ($2K/seat/year), no iOS control, no headless mode

**IT Support Engineers (Marcus)**
- Enterprise helpdesk supporting BYOD employees
- Stack: Windows workstation, MDM for Android/iOS
- Pain: Every solution requires cloud infrastructure; can't self-host

**Content Creators (Yuki)**
- YouTubers/educators recording iOS/Android app walkthroughs
- Stack: Windows + OBS + Elgato capture cards
- Pain: $150 hardware, Mac-only iOS option, no interactive control during recording

---

## 3. Core Value Proposition

**Open Source** — Fully auditable, community-driven, no vendor lock-in
**Cross-Platform** — One tool for both Android AND iOS on all desktop OS
**E2E Encryption** — X25519 ECDH key exchange + ChaCha20-Poly1305 AEAD encryption on every session. Zero-knowledge, no cloud routing, privacy-first
**Low Latency** — Sub-20ms USB, sub-60ms WiFi, hardware-accelerated

---

## 4. MVP Features (Months 1-5)

| Feature | Description | Priority |
|---------|-------------|----------|
| Android USB Mirror | Plug in Android phone, mirror appears automatically | P0 |
| Interactive Control | Full tap/drag/scroll/keyboard control on Android | P0 |
| E2E Encryption | X25519 ECDH key exchange + ChaCha20-Poly1305 AEAD + HKDF-SHA256 session key derivation on every session | P0 |
| Tauri Desktop App | Cross-platform desktop shell with wgpu rendering | P0 |

---

## 5. Year 1 Features (v1.0)

| Feature | Description |
|---------|-------------|
| Android WiFi Mirror | QUIC transport, mDNS discovery, adaptive bitrate |
| iOS Mirror (Read-Only) | Companion app + ReplayKit capture, USB + WiFi |
| Headless CLI | Scriptable automation for QA pipelines |
| Session Recording | H.264 MP4 output with accurate timestamps |
| Device Management | Persistent registry, nicknames, per-device settings |

---

## 6. Out of Scope (Year 1)

- **iOS Interactive Control** — Deferred to Year 2 (Apple sandboxing constraints)
- **WAN Relay** — Cloud relay for remote access deferred to Year 2
- **Multi-Device Tiling** — Multiple simultaneous devices deferred to Year 2
- **AI Features** — Diagnostics, smart bitrate, test generation deferred

---

## 7. Business Goals (Year 1)

- Ship v1.0 by Q1 2027 with Android full-feature support and iOS read-only mirror
- Reach 5,000 GitHub stars within 60 days of public launch
- Establish three enterprise design partners willing to test and provide feedback
- Generate first $10K MRR from relay subscriptions within 6 months of launch
- Build a contributor community of 20+ active GitHub contributors

---

## 8. Product Goals (Year 1)

- USB latency ≤15ms on Android; WiFi latency ≤55ms on clean LAN
- iOS mirroring functional on all three desktop platforms via companion app
- All streams encrypted with audited crypto primitives; no plaintext device data
- Zero-step Android USB connection (plug in = mirror starts automatically)
- CLI headless mode functional for basic QA automation workflows

---

## 9. Success Metrics

### Acquisition
| Metric | Target (6 months) | Target (12 months) |
|--------|-------------------|-------------------|
| GitHub Stars | 5,000 | 15,000 |
| Monthly Active Installs | 2,000 | 10,000 |

### Quality
| Metric | Target |
|--------|--------|
| USB Latency P50 (Android) | ≤ 15ms |
| WiFi Latency P50 (Android) | ≤ 55ms |
| Session Crash Rate | < 1% |
| Connection Success Rate | > 90% |

### Business
| Metric | Target (12 months) |
|--------|-------------------|
| Relay Subscription MRR | $10,000 |
| Enterprise Design Partners | 5 |

---

## 10. User Stories

### Android Developer (Alex)
- **US-001:** Plug in Android phone → mirror appears within 5s (P0)
- **US-002:** Type on keyboard → text appears in Android app (P0)
- **US-003:** Mirror over WiFi without USB cable (P1)
- **US-004:** See latency indicator during demos (P2)
- **US-005:** Full-screen mode for Zoom sharing (P1)

### QA Engineer (Sofia)
- **US-006:** Automate taps/swipes from CI pipeline (P0)
- **US-007:** Take screenshots during automated tests (P0)
- **US-008:** Verify device traffic is encrypted (P1)
- **US-009:** Connect to multiple devices simultaneously (P3)
- **US-010:** Export session logs to JSON for audit (P2)

### IT Support (Marcus)
- **US-011:** View employee screen with consent (P1)
- **US-012:** All traffic stays within corporate network (P0)
- **US-013:** Self-host relay server for WAN sessions (P2)

### Content Creator (Yuki)
- **US-014:** Mirror iPhone to Windows PC for recording (P0)
- **US-015:** Native aspect ratio with no distortion (P0)
- **US-016:** Record mirrored session to local MP4 (P2)
- **US-017:** Forward audio from iOS app to PC (P3)

### Privacy Power User (Priya)
- **US-018:** Inspect source code to verify encryption (P0)
- **US-019:** Use on air-gapped network with zero internet (P0)
- **US-020:** Explicit opt-in for telemetry (P1)

---

## 11. Feature Map

| Feature | MVP (M1-M5) | v1.0 (M6-M12) | v2.0 (Year 2) |
|---------|-------------|----------------|---------------|
| Android USB Mirror | ✅ | ✅ | ✅ |
| Android Interactive Control | ✅ | ✅ | ✅ |
| Android WiFi Mirror | ❌ | ✅ | ✅ |
| E2E Encryption | ✅ | ✅ | ✅ |
| Tauri Desktop App | ✅ | ✅ | ✅ |
| iOS Mirror (Read-Only) | ❌ | ✅ | ✅ |
| iOS Interactive Control | ❌ | ❌ | ✅ |
| CLI Headless Mode | ❌ | ✅ | ✅ |
| Session Recording | ❌ | ✅ | ✅ |
| WAN Relay | ❌ | ❌ | ✅ |
| Multi-Device Tiling | ❌ | ❌ | ✅ |
| AI Features | ❌ | ❌ | ✅ |

---

## 12. Assumptions & Dependencies

### Assumptions
- Android devices supporting API 21+ (Android 5.0) will work (covers >99% active devices)
- iOS companion app will be accepted by App Store using standard ReplayKit patterns
- Users on Windows will tolerate Apple Mobile Device Support driver installation
- WiFi latency on modern networks averages 30-50ms RTT on LAN

### Dependencies
- libimobiledevice (LGPL 2.1) for iOS USB tunneling on desktop
- ffmpeg (LGPL 2.1) for hardware-accelerated video decode on desktop
- quinn Rust crate for QUIC transport (v0.11+ API stability)
- wgpu Rust crate for GPU rendering (Vulkan/Metal/D3D12 availability)
- GitHub Actions for CI/CD (reproducible builds)
