# OpenMirror

Open-source, end-to-end encrypted, cross-platform screen mirroring and control.

**Android USB + WiFi** · **E2E encrypted** · **Touch + keyboard control**

---

## Status

v0.2.0-alpha: USB and WiFi mirroring with E2E encryption and interactive control.

- Encrypted video streaming (X25519 + ChaCha20-Poly1305)
- WiFi mirroring via QUIC transport with mDNS discovery
- Adaptive bitrate (1-20 Mbps)
- Touch input injection (tap, swipe)
- Keyboard input injection
- Dashboard with device discovery and session management

## Requirements

- **Desktop**: Linux (X11/Wayland), macOS, or Windows
- **Android**: Device with USB debugging enabled
- **ADB**: Must be installed and in PATH
- **Rust**: nightly-2026-07-07 toolchain (for Specta compatibility)

## Quick Start

```bash
# Build the desktop app
cargo build -p openmirror-desktop

# Build the Android APK
cd android-server && ./gradlew assembleDebug

# Run the desktop app
RUST_LOG=openmirror=debug cargo run -p openmirror-desktop
```

1. Connect your Android device via USB
2. Click "Deploy & Launch" in the dashboard
3. Grant screen capture permission on the device
4. Click "Connect" to start mirroring

## Architecture

| Path | Purpose |
|------|---------|
| `crates/core` | Shared Rust library: crypto, protocol, transport |
| `crates/desktop` | Tauri desktop app (video render + input injection) |
| `android-server/` | Kotlin server APK (capture + encode + stream) |
| `docs/` | Architecture and protocol documentation |

## License

- Core crates (`crates/core`, `crates/desktop`): **Apache 2.0**
- Relay server (`crates/relay`): **AGPL-3.0**

## Architecture

See [PROTOCOL.md](./PROTOCOL.md) for wire protocol specification.
