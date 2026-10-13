# OpenMirror

Open-source, end-to-end encrypted, cross-platform screen mirroring and control.

**Android USB + WiFi** · **iOS Read-only** · **E2E encrypted** · **Touch + keyboard control**

---

## Status

v1.0.0: Full-featured screen mirroring with iOS support.

- Encrypted video streaming (X25519 + ChaCha20-Poly1305)
- WiFi mirroring via QUIC transport with mDNS discovery
- iOS companion app (read-only mirroring via ReplayKit)
- Audio forwarding (Opus codec)
- Adaptive bitrate (1-20 Mbps)
- Touch input injection (tap, swipe)
- Keyboard input injection
- Dashboard with device discovery and session management
- Device-frame mirror view (true aspect, rounded bezel, theme backdrop — macOS iPhone Mirroring style)
- CLI automation interface

## Mirror view

![Mirror view: device screen at true aspect inside a rounded bezel, centered over the theme backdrop](docs/screenshots/mirror-view.png)

## Requirements

### Desktop
- **OS**: Linux (X11/Wayland), macOS 12+, or Windows 10+
- **ADB**: Must be installed and in PATH (for Android)
- **Rust**: stable toolchain (pinned in `rust-toolchain.toml`)

### Android
- Device with USB debugging enabled
- Android 5.0+ (API 21+)

### iOS
- iOS 14+ device
- Companion app installed via Xcode

## Installation

### Pre-built Binaries

Download the latest release from [GitHub Releases](https://github.com/openmirror/openmirror/releases).

| Platform | Package |
|----------|---------|
| macOS | `.dmg` |
| Windows | `.msi` |
| Linux | `.AppImage`, `.deb`, `.rpm` |

### Build from Source

```bash
# Clone the repository
git clone https://github.com/openmirror/openmirror.git
cd openmirror

# Build the desktop app
cargo build --release -p openmirror-desktop

# Build the Android APK
cd android-server && ./gradlew assembleDebug

# Build the iOS app (requires Xcode)
cd ios-app && xcodebuild -scheme OpenMirrorApp
```

## Quick Start

### Android

1. Connect your Android device via USB
2. Run `openmirror devices` to verify connection
3. Run `openmirror deploy <path/to/server.apk>` to install the server APK
4. Run `openmirror connect` to start mirroring
5. Grant screen capture permission on the device

### iOS

1. Open `ios-app/OpenMirrorApp.xcodeproj` in Xcode
2. Build and install on your iOS device
3. Open OpenMirror on your desktop
4. Your iOS device will appear automatically via WiFi
5. Click "Mirror" to start mirroring

### CLI

```bash
# List connected devices
openmirror devices

# Connect to a device
openmirror connect <serial>

# Send input events
openmirror input tap 500 500
openmirror input swipe 100 500 500 500
openmirror input key 4  # Back key
openmirror input text "Hello World"

# Capture screenshot
openmirror screenshot --output screenshot.png
```

## Known Issues

- CLI input (`openmirror input …`) runs the on-device `input` command over ADB, adding ADB round-trip latency; mirror-view control uses the encrypted control channel with on-device `InputManager` injection instead
- Input injection requires `INJECT_EVENTS` (signature-level); on failure events are dropped; logged when the injector is unavailable or throws (logcat tag `OpenMirrorInput`)
- Scroll is delivered as an `ACTION_SCROLL` axis event at the device's last touch position, not under the desktop cursor
- iOS mirroring is read-only (control coming in future release)
- WiFi mirroring requires both devices on the same network
- Some Android devices may require additional configuration for audio forwarding

## Troubleshooting

### Device Not Detected

1. Ensure USB debugging is enabled on your Android device
2. Run `adb devices` to verify ADB connection
3. Try `adb kill-server && adb start-server` to restart ADB

### Connection Fails

1. Check that the OpenMirror server is running on the device
2. Ensure port 7100 is not blocked by firewall
3. Try connecting via WiFi instead of USB

### No Audio

1. Ensure audio forwarding is enabled in settings
2. Check that the device is not muted
3. Verify audio permissions are granted

### Low Frame Rate

1. Reduce bitrate in settings
2. Ensure USB 3.0 connection (for USB mirroring)
3. Check network congestion (for WiFi mirroring)

## Architecture

| Path | Purpose |
|------|---------|
| `crates/core` | Shared Rust library: crypto, protocol, transport |
| `crates/desktop` | Tauri desktop app (video render + input injection) |
| `crates/cli` | CLI automation interface |
| `android-server/` | Kotlin server APK (capture + encode + stream) |
| `ios-app/` | iOS companion app (ReplayKit capture) |

## License

Full texts: [`LICENSE`](LICENSE) (Apache-2.0) and [`LICENSE-AGPL`](LICENSE-AGPL) (AGPL-3.0); scope summary in [`NOTICE`](NOTICE).

- Core crates (`crates/core`, `crates/desktop`, `crates/cli`): **Apache 2.0**
- Android server (`android-server/`): **Apache 2.0**
- iOS app (`ios-app/`): **Apache 2.0**
- Relay server (`relay-server/`, planned per `docs/TRD`): **AGPL-3.0**
