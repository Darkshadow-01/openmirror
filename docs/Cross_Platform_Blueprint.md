# OpenMirror — Cross-Platform Architecture & Rollout Blueprint

Status: **Approved (2026-12-20)**  
Reference experience: Apple iPhone Mirroring (`https://support.apple.com/en-us/120421`)

## 1. Approved Technology Stack

| Layer | Technology | Rationale |
|---|---|---|
| Desktop Shell | **Rust + Tauri 2** | Native installers, tiny binary, low idle RAM, typed `tauri-specta` IPC |
| Video Surface | **Native `wgpu` GPU Surface** (Vulkan / D3D12 / Metal) | Replaces WebView `<canvas>` pull (`frame://`) to eliminate RGBA CPU readback and GC jitter |
| UI Chrome | **React 18 + Radix UI + Tailwind** | Accessible floating dock, menus, Settings sheet, SAS verification, drag-and-drop tray |
| Core Engine | **Rust (`openmirror-core`)** | Single shared X25519 + HKDF-SHA256 + ChaCha20-Poly1305 crypto, framing, QUIC/USB transports |
| Android Agent | **Native Kotlin** | `MediaProjection`, `MediaCodec` H.264/H.265, shell-UID input injector, `AudioPlaybackCapture`, `NotificationListenerService` |
| iOS Agent | **Native Swift (SwiftUI)** | `ReplayKit` `RPBroadcastUploadExtension` (<50 MB RAM budget) + `VideoToolbox` + `Network.framework` QUIC + Developer Mode WDA/XCTest control bridge |
| Local Persistence | **SQLite + OS Keychain** | Zero cloud dependency for USB/LAN; private keys live exclusively in KWallet / Secret Service / Credential Manager / Keychain |

## 2. Security Non-Negotiables

- Mandatory end-to-end encryption (`X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`) on every USB and LAN session path — zero plaintext fallback.
- Monotonic replay protection per channel.
- Zero private keys in SQLite.
- Zero cloud dependency for USB or LAN mirroring.
- No telemetry without explicit opt-in.

## 3. Multiplexed Wire Protocol Streams

Over **QUIC** (`quinn` on desktop, `kwik` on Android, `Network.framework` on iOS), each channel uses its own stream to prevent head-of-line blocking (e.g., drag-and-drop transfers never stall video or touch input). Over **USB** (ADB / `usbmuxd`), frames share the encrypted multiplexed envelope with strict priority scheduling (`Control` > `Video` > `Audio` > `Clipboard`/`Notification` > `FileChunk`).

| Stream / Channel | Direction | Priority | Notes |
|---|---|---|---|
| Handshake & SessionInfo | Bidirectional | Critical | X25519 KEX, capability bits, sanitized display name (64 bytes max) |
| Video (`H.264`/`H.265`) | Device → Desktop | Real-time | Newest-wins drop-old queue, CBR, 0 B-frames, adaptive 1–25 Mbps |
| Audio (`Opus` 48 kHz) | Device → Desktop | Real-time | 20 ms jitter buffer, mute toggle, optional A/V PTS sync |
| Control | Desktop → Device | Immediate | Bounded touch/key/keycode/scroll/nav; blocked until SAS verified on untrusted peers |
| Clipboard | Bidirectional | Normal | SHA-256 digest dedupe (prevents echo loops), pause toggle |
| Notifications | Device → Desktop | Normal | Title, body, app name, icon, optional quick-reply action |
| File Transfer | Bidirectional | Background | Chunked, resumable, SHA-256 verified, rate-limited |
| Heartbeat & ABR | Bidirectional | Low | RTT + decode P50 feedback, seamless USB ↔ LAN promotion/fallback |

## 4. Native GPU Video Surface Migration (Phase A)

Current path (`crates/desktop/src/render/mod.rs`):
`H.264 → FFmpeg decode → NV12 → wgpu compute shader → CPU RGBA readback → frame:// fetch → Canvas2D`

Target path:
`H.264/H.265 → FFmpeg HW decode (VAAPI / D3D11VA / VideoToolbox) → NV12/P010 GPU texture → wgpu native child surface (Vulkan / D3D12 / Metal) → bezel & scale compositing`

### Wayland / Fedora Kinoite Notes
- Position the native surface via a dedicated subsurface aligned to the viewport frame rect while keeping the floating top dock, menus, and dialogs on the compositor layer above.
- **Implementation status (#71/#88, 2026-12-22):** NV12→wgpu compositor/present path, Fit/Native/Integer + bezel layout, `surface:rect` reporting, touch-geometry agreement, and Wayland subsurface alignment math are implemented and unit/Playwright-tested. Any surface create/present failure falls back to `frame://`; with no wgpu adapter, CPU NV12→RGBA conversion keeps the fallback painting. The native path stays opt-in (`OPENMIRROR_NATIVE_SURFACE=1`/`true`/`yes`), and hardware decode is gated by `OPENMIRROR_HW_DECODE=off` with per-frame software fallback. The dedicated `wl_subsurface`/child surface creation + live KDE/Kinoite presentation, real hardware decode output (this host exposes no H.264 VAAPI profile), and the `<15 ms` / `<120 MB` end-to-end targets remain **pending device/display verification**. See `docs/compatibility.md` §Latency for measured vs pending rows.
- Target **≤ 15 ms P50 USB latency** and **≤ 120 MB active RAM** at 1080p60.
- Package as a Flatpak (`packaging/linux/flatpak/dev.openmirror.desktop.yml`) with seat-scoped udev rules (`packaging/linux/udev/51-openmirror-android.rules`) so users never need to layer packages onto Kinoite's immutable `rpm-ostree` base image.

## 5. Phased Rollout Sequence

1. **Phase A — Android + Fedora Kinoite (USB)**: Native `wgpu` GPU surface (VAAPI/Vulkan), Flatpak bundle, udev rules, KWallet identity storage, automated latency bench (`≤ 15 ms` P50 USB).
2. **Phase B — Wireless LAN & v1 Continuity (Android + Kinoite)**: QUIC (`quinn` ↔ `kwik`), mDNS `_openmirror._tcp.local`, TOFU pairing, seamless USB ↔ LAN fallback, Opus audio (`cpal`), bidirectional clipboard sync, KDE Plasma notification mirroring + quick-reply, encrypted chunked drag-and-drop file transfer.
3. **Phase C — Desktop Expansion (Windows, Ubuntu, Arch Linux)**: Windows D3D11VA/D3D12 + Credential Manager + MSI/winget + WinRT toasts; Ubuntu `.deb`/Flatpak + GNOME portals + Secret Service + NVDEC fallback; Arch `PKGBUILD`/AUR recipe + PipeWire/VAAPI/NVIDIA Wayland docs.
4. **Phase D — macOS & iOS (Developer Mode Control Day 1)**: macOS VideoToolbox/Metal + Keychain + notarized `.dmg`; iOS SwiftUI companion + `RPBroadcastUploadExtension` streaming encoded NAL units over local IPC to stay safely under Apple's 50 MB Jetsam cap + `usbmuxd`/`iproxy` USB & `Network.framework` QUIC LAN + WebDriverAgent/XCTest control bridge for day-one touch/key/scroll control.

## 6. iOS Platform Limits (Documented Honestly)

- **Cannot mirror a locked iPhone**: Apple reserves locked-device Continuity mirroring for its private Sequoia/iOS 18 system APIs.
- **ReplayKit consent prompt**: User must physically accept screen recording on iOS.
- **Extension memory ceiling**: Broadcast extension must target **≤ 40 MB** (below Apple's 50 MB Jetsam limit) by performing encryption and QUIC networking in the main app process.
- **Developer Mode banner**: iOS displays *"Automation Running — Hold both volume buttons to stop"* while XCTest/WDA control is active.
