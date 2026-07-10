# Implementation Plan: Build Phases 7–12

## Phase 7: iOS Companion App

### Task: Xcode Project Setup
- [x] Create OpenMirrorApp Xcode project with SwiftUI
- [x] Add BroadcastExtension target
- [x] Configure app groups for extension ↔ app IPC
- [x] Add CryptoKit framework dependency
- [x] Add Network.framework dependency
- [x] Set up entitlements (App Groups, Background Modes)

### Task: Broadcast Extension
- [x] Implement BroadcastUploadHandler extending RPBroadcastSampleHandler
- [x] Set up sample buffer processing pipeline
- [x] Implement Darwin socket IPC (extension → main app)
- [x] Handle extension lifecycle (start, pause, finish)
- [x] Add error handling for denied permissions

### Task: Video Encoding
- [x] Create VTCompressionSession with kVTCompressionPropertyKey_RealTime = true
- [x] Configure H.264 encoding (CBR, keyframe interval 500ms)
- [x] Implement CMSampleBuffer → H.264 frame extraction
- [x] Add bitrate adaptation based on network conditions
- [x] Handle encoder reset on resolution change

### Task: QUIC Server
- [x] Implement NWListener on port 7200
- [x] Set up Bonjour advertisement (_openmirror._tcp.local)
- [x] Implement TLS certificate generation (self-signed)
- [x] Add connection acceptance and management
- [x] Implement stream multiplexing (video, control, heartbeat)

### Task: Encryption Handshake
- [x] Generate X25519 keypair using CryptoKit
- [x] Implement ECDH shared secret computation
- [x] Derive session keys via HKDF-SHA256
- [x] Implement ChaCha20-Poly1305 frame encryption
- [x] Add SAS fingerprint display (SHA256 → BIP39)
- [x] Implement replay protection (sequence number monotonicity)

### Task: UI Screens
- [x] Design onboarding flow (Screen Recording explanation + animation)
- [x] Implement onboarding screen with step-by-step guide
- [x] Design status screen layout (connection, fingerprint, bytes)
- [x] Implement status screen with real-time updates
- [x] Add "How to start" help drawer

### Task: Desktop Integration
- [x] Parse mDNS caps=ios-ro TXT record on desktop
- [x] Display "Read-only" badge for iOS devices in dashboard
- [x] Show distinct iOS device icon
- [x] Disable keyboard/mouse capture for iOS devices
- [x] Add iOS-specific device card states

### Task: Cross-Platform Testing
- [ ] Test iOS companion ↔ macOS desktop connection
- [ ] Test iOS companion ↔ Windows desktop connection
- [ ] Test iOS companion ↔ Linux desktop connection
- [ ] Verify encryption handshake on all platforms
- [ ] Test WiFi discovery and connection flow

---

## Phase 8: iOS USB Transport

### Task: usbmuxd Protocol Client
- [x] Implement usbmuxd protocol in Rust (core/src/transport/usbmuxd.rs)
- [x] Add iOS device enumeration via usbmuxd
- [x] Implement device change notification listener
- [x] Add connection management (connect/disconnect)

### Task: Trust Pairing
- [x] Implement plistd/lockdownd handshake
- [x] Add trust dialog handling (pair record)
- [x] Store pair records in keychain
- [x] Handle pairing errors and retry logic

### Task: Port Forwarding
- [x] Implement iproxy-equivalent in Rust
- [x] Forward desktop port → device port over USB
- [x] Handle connection cleanup on disconnect
- [x] Add timeout and keepalive mechanisms

### Task: Platform-Specific Integration
- [x] macOS: Use system usbmuxd (ships with Xcode)
- [x] macOS: Add fallback to libimobiledevice binaries
- [x] Windows: Bundle iproxy.exe
- [x] Windows: Detect Apple Mobile Device Support driver
- [x] Windows: Show install prompt if missing
- [x] Linux: Depend on usbmuxd system package
- [x] Linux: Add install instructions to docs

### Task: USB↔WiFi Handoff
- [x] Detect when same device is both USB and WiFi discovered
- [x] Prefer USB over WiFi for same device
- [x] Implement seamless handoff (no session interruption)
- [x] Auto-fallback: USB disconnect → WiFi if available
- [x] Handle edge cases (WiFi unavailable, both disconnect)

---

## Phase 9: Audio + CLI

### Task: Android Audio Capture
- [x] Add AudioRecord with REMOTE_SUBMIX source
- [x] Configure 16-bit, 44.1kHz mono capture
- [x] Implement PCM buffer management
- [x] Add error handling for permission denied
- [ ] Test on Android 5.0+ devices

### Task: Opus Encoding (Android)
- [x] Add libopus dependency (JNI/Kotlin FFI)
- [x] Implement Opus encoder initialization
- [x] Configure encoder (44.1kHz, mono, 128kbps)
- [x] Implement PCM → Opus frame encoding
- [x] Add frame header with timestamp

### Task: Wire Protocol Extension
- [x] Add AudioFrame type to protocol/frame.rs
- [x] Implement audio frame serialization
- [x] Add audio frame to encryption pipeline
- [x] Update frame codec for audio support
- [x] Add audio metadata (sample rate, channels)

### Task: Desktop Audio Playback
- [x] Add opus-rs dependency for decoding
- [x] Implement Opus → PCM decoding
- [x] Add cpal dependency for cross-platform playback
- [x] Configure audio output (44.1kHz, mono)
- [x] Implement audio buffer queue

### Task: Audio/Video Sync
- [x] Align presentation timestamps
- [x] Implement 20ms audio buffer
- [x] Add sync algorithm (video drives, audio follows)
- [x] Handle network jitter
- [ ] Test sync accuracy

### Task: Audio UI
- [x] Add mute toggle to session toolbar
- [x] Implement volume control
- [x] Show audio level indicator
- [x] Handle audio device changes

### Task: CLI Commands
- [x] Implement openmirror devices (list USB + mDNS)
- [x] Implement openmirror connect <serial> [--transport usb|wifi]
- [x] Implement openmirror input tap <x> <y>
- [x] Implement openmirror input swipe <x1> <y1> <x2> <y2> [--duration-ms]
- [x] Implement openmirror input key <keycode>
- [x] Implement openmirror input text "hello world"
- [x] Implement openmirror screenshot [--output path.png]
- [x] Implement openmirror record [--output path.mp4] [--duration-secs]
- [x] Implement openmirror sessions list [--since] [--format json]
- [x] Implement openmirror sessions export
- [x] Add --json flag to all commands
- [x] Add --device flag for multi-device targeting

### Task: gRPC API
- [x] Define proto/openmirror.proto service
- [x] Implement tonic gRPC server (localhost:50051)
- [x] Add server mode flag
- [x] Create Python client example
- [x] Create JavaScript/Node.js client example
- [x] Write gRPC API documentation

---

## Phase 10: Performance Optimization

### Task: Latency Measurement
- [x] Add timestamp injection at capture stage
- [x] Add timestamp at encode stage
- [x] Add timestamp at transport write
- [x] Add timestamp at decrypt stage
- [x] Add timestamp at decode stage
- [x] Add timestamp at render stage
- [x] Calculate end-to-end latency
- [x] Store latency data for profiling

### Task: Pipeline Profiling
- [x] Implement profiling infrastructure
- [x] Identify top 3 latency sources (USB)
- [x] Identify top 3 latency sources (WiFi)
- [x] Create profiling report format
- [x] Add profiling to benchmark suite

### Task: Android Tuning
- [x] Set MediaCodec KEY_PRIORITY = realtime
- [x] Set MediaCodec KEY_LATENCY = 0
- [x] Disable B-frames
- [x] Optimize keyframe interval
- [ ] Test on multiple devices

### Task: Desktop Decoder Tuning
- [x] Set AV_CODEC_FLAG2_FAST on FFmpeg decoder
- [x] Set thread_count = 1
- [x] Enable hwaccel (VideoToolbox/D3D11VA/VAAPI)
- [x] Optimize frame buffer size
- [x] Add software fallback

### Task: QUIC Tuning
- [x] Disable pacing for real-time mode
- [x] Set initial cwnd = 10
- [x] Optimize stream priorities
- [ ] Test on various network conditions
- [x] Add congestion control tuning

### Task: wgpu Optimization
- [x] Set PresentMode::Mailbox or Immediate (N/A: uses WebView canvas)
- [x] Optimize texture upload (N/A: uses WebView canvas)
- [x] Reduce GPU memory allocations (N/A: uses WebView canvas)
- [ ] Test on Vulkan/Metal/D3D12

### Task: Frame Queue Optimization
- [x] Implement backpressure (drop old frames)
- [x] Never block encode pipeline
- [x] Optimize queue size
- [x] Add frame drop metrics

### Task: Benchmark Suite
- [x] Create automated latency test suite
- [ ] Test on emulator
- [ ] Test on real device
- [ ] Generate performance report
- [x] Add to CI pipeline

### Task: Target Verification
- [ ] Verify USB P50 ≤ 15ms
- [ ] Verify WiFi P50 ≤ 55ms
- [ ] Document performance results
- [x] Create performance dashboard

---

## Phase 11: Polish + Enterprise Preview

### Task: Onboarding Flow
- [x] Design 5-step onboarding for Android
- [x] Design 5-step onboarding for iOS
- [x] Implement step-by-step guide component
- [x] Add progress indicator
- [x] Add skip option
- [x] Store completion state

### Task: Empty States
- [x] Design empty state illustrations
- [x] Implement for "No devices" state
- [x] Implement for "No sessions" state
- [x] Implement for "Connection failed" state
- [x] Add clear CTAs for each state

### Task: Animations
- [x] Add 150ms ease-out transitions
- [x] Implement state change animations
- [x] Add loading indicators
- [ ] Test on all platforms

### Task: Accessibility
- [x] Audit keyboard navigation
- [x] Add screen reader support
- [x] Implement focus management
- [ ] Test with VoiceOver (macOS)
- [ ] Test with NVDA (Windows)
- [ ] Test with Orca (Linux)

### Task: Light Mode
- [x] Design light mode color palette
- [x] Implement light mode toggle
- [x] Test all components in light mode
- [x] Ensure contrast ratios meet WCAG AA

### Task: System Tray
- [x] Implement system tray icon
- [x] Add "Connect last device" quick action
- [x] Add "Quit" option
- [ ] Test on all platforms

### Task: Session Recording
- [x] Implement openmirror record CLI command
- [x] Add UI toggle for recording
- [x] Implement FFmpeg muxer (H.264 MP4)
- [x] Use session timestamps for accurate playback
- [x] Add configurable output directory
- [x] Implement file naming (openmirror-<device>-<timestamp>.mp4)
- [x] Add recording indicator in UI

### Task: Documentation Site
- [x] Set up GitHub Pages / Vercel
- [x] Create quickstart guide
- [x] Create architecture docs
- [x] Create protocol spec
- [x] Create API reference
- [x] Deploy to docs.openmirror.dev

### Task: Video Demo
- [ ] Record 90-second demo
- [x] Show Android USB mirror + control
- [x] Show iOS WiFi mirror
- [ ] Edit and publish
- [ ] Add to README

### Task: Protocol Specification
- [x] Finalize Wire Protocol v1.0
- [x] Document all frame types
- [x] Document encryption scheme
- [x] Add versioning
- [x] Publish as stable spec

---

## Phase 12: v1.0 Release

### Task: Code Freeze (Week 45)
- [ ] Announce code freeze
- [ ] Stop feature development
- [ ] Begin regression testing
- [ ] Fix critical bugs only

### Task: Regression Testing
- [ ] Run full test suite on macOS
- [ ] Run full test suite on Windows
- [ ] Run full test suite on Linux
- [ ] Test Android USB mirroring
- [ ] Test Android WiFi mirroring
- [ ] Test iOS USB mirroring
- [ ] Test iOS WiFi mirroring
- [ ] Test audio forwarding
- [ ] Test CLI commands
- [ ] Test gRPC API
- [ ] Document test results

### Task: Release Binaries
- [ ] Build macOS .dmg
- [ ] Sign macOS with Developer ID
- [ ] Notarize macOS
- [ ] Build Windows .msi
- [ ] Sign Windows with EV certificate
- [ ] Build Linux .AppImage
- [ ] Build Linux .deb
- [ ] Build Linux .rpm

### Task: Security & Compliance
- [ ] Generate SHA256 checksums
- [ ] Generate SBOM (Software Bill of Materials)
- [x] Update SECURITY.md with disclosure process
- [ ] Run cargo audit
- [ ] Run npm audit

### Task: Documentation
- [x] Update CHANGELOG.md for v1.0
- [x] Update README with install instructions
- [x] Add known issues section
- [x] Add troubleshooting guide

### Task: Release Process
- [ ] Create v1.0.0 tag
- [ ] Create GitHub Release
- [ ] Upload all binaries
- [ ] Attach checksums
- [ ] Attach SBOM
- [ ] Publish release notes

### Task: Launch Activities
- [ ] Write blog post "Introducing OpenMirror v1.0"
- [ ] Submit to Show HN
- [ ] Post to r/selfhosted
- [ ] Post to r/androiddev
- [ ] Post to r/Privacy
- [ ] Launch relay waitlist page
- [ ] Launch sponsorship page (GitHub Sponsors + Open Collective)

## Phase: Review Fixes
- [x] Task: Apply review suggestions b5cb63b
