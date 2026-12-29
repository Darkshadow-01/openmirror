# OpenMirror iOS Companion (Skeleton — Deferred to Phase 6)

> **Current status: Skeleton only — not buildable or verified.**
> There is no `.xcodeproj`, app icon set, `PrivacyInfo.xcprivacy`, App Group entitlement, or desktop iOS transport in this repository. Do not treat iOS mirroring or control as implemented.

Contains 6 uncompiled Swift source sketches intended as starting notes for Phase 6:
1. **OpenMirrorApp** (SwiftUI, iOS 16+) — sketches for `SessionCrypto`, `QuicMirrorServer`, and `DeveloperModeBridge`.
2. **BroadcastExtension** (`RPBroadcastUploadExtension`) — `BroadcastUploadHandler.swift` configures `VTCompressionSession`, but `forwardEncodedSample(_:)` is currently a no-op (`_ = sample`) with no App Group socket IPC.

## Planned Phase 6 Requirements (Pending Hardware & Xcode)
1. Create the Xcode project, entitlements, and `PrivacyInfo.xcprivacy` manifest.
2. Add cross-language CryptoKit parity tests against shared Rust/Kotlin wire vectors.
3. Implement App Group socket IPC from ReplayKit while staying under Apple's **50 MB Jetsam cap**.
4. Implement Bonjour (`_openmirror._tcp.local`) + QUIC transport and desktop-side pairing/decode.
5. Evaluate optional Developer Mode + UI Automation + signed XCTest/WDA control bridge on physical hardware (currently **unverified**).

## Known Apple Platform Limits
- Cannot mirror a locked iPhone (reserved by Apple's private Continuity APIs).
- ReplayKit requires physical user consent for screen recording.
- Active XCTest/WDA control shows iOS's persistent *"Automation Running"* banner and requires Developer Mode plus a signed runner.
