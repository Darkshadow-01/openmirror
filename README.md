# OpenMirror

Open-source, end-to-end encrypted screen mirroring and control for Android over USB.

**Android USB** · **E2E encrypted** · **Touch + keyboard control**

---

## Status

Current tree is the Android-over-USB core. The Android agent also carries the
Phase 2e LAN server (QUIC/mDNS/audio/notifications/clipboard/file transfer) pending
a desktop QUIC peer; no desktop WiFi/QUIC transport exists yet. Other planned
features in `docs/` (iOS, CLI, relay) are deferred.

- USB deploy and launch of the Android server APK over ADB
- Encrypted video streaming (X25519 + ChaCha20-Poly1305)
- SAS fingerprint verification and rejection in the desktop UI
- Touch, key, keycode, scroll, and screenshot controls (device-side rotate is not implemented yet)
- Local desktop database (`app.db`) initialized with `app_settings` schema, exposed via validated `get_app_settings` / `set_app_setting` IPC commands
- Backend capability flags (`get_capabilities`) gating unimplemented Phase 2–6 UI controls honestly
- Device-frame mirror view (true aspect, rounded bezel, theme backdrop)

## Mirror view

![Mirror view: device screen at true aspect inside a rounded bezel, centered over the theme backdrop](docs/screenshots/mirror-view.png)

## Requirements

### Desktop
- **OS**: Linux (X11/Wayland), macOS 12+, or Windows 10+
- **OS keychain**: the desktop identity is stored in the OS keychain; on Linux this requires Secret Service (GNOME Keyring or KWallet). If unavailable, the session fails instead of silently regenerating the TOFU identity.
- **Linux build deps**: `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libdbus-1-dev` (Debian/Ubuntu names)
- **ffmpeg test deps** (for `--features ffmpeg`): `clang`, `libclang-dev`, `libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libswscale-dev`, `libswresample-dev`, `libavfilter-dev`, `libavdevice-dev` (Debian/Ubuntu names). If ffmpeg lives in a non-system prefix, set `FFMPEG_DIR`, `LIBRARY_PATH`, `LD_LIBRARY_PATH`, `LIBCLANG_PATH`, and `BINDGEN_EXTRA_CLANG_ARGS` as needed.
- **ADB**: Must be installed and in PATH
- **Rust**: stable toolchain (pinned in `rust-toolchain.toml`)
- **Node.js**: 20+ for building the desktop frontend and running Playwright

### Android build and tests
- **JDK 17** (`JAVA_HOME` pointing at the JDK 17 install)
- **Android SDK** (`ANDROID_HOME` set; compileSdk 34)
- **Device** with USB debugging enabled, Android 6.0+ (API 23+)

Run `./scripts/check.sh` for local checks mirroring CI (see [CONTRIBUTING.md](./CONTRIBUTING.md)).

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
# Build the desktop app
cargo build --release -p openmirror-desktop

# Build the Android server APK
cd android-server && ./gradlew :server-apk:assembleDebug
```

## Quick Start

1. Connect your Android device via USB with USB debugging enabled
2. Launch the desktop app
3. Connect to the device; the app deploys and launches the server APK over ADB
4. Grant screen capture permission on the device
5. Verify the SAS fingerprint shown on both sides, then control the device from the desktop

## Known Issues

- Input injection uses a shell-UID helper launched over ADB (`app_process`)
  because `INJECT_EVENTS` is signature-level and not grantable to sideloaded
  apps. The app forwards only already-decrypted, SAS-trusted control events to
  the helper over per-deployment token-authenticated device loopback IPC;
  desktop↔device video and control transport stays E2E encrypted. If the
  helper is unavailable or injection fails, events are dropped and logged
  under `OpenMirrorInput` / `OpenMirrorInjector`.
- Scroll is delivered as an `ACTION_SCROLL` axis event at the device's last touch position, not under the desktop cursor.

## Troubleshooting

### Device Not Detected

1. Ensure USB debugging is enabled on your Android device
2. Run `adb devices` to verify ADB connection
3. Try `adb kill-server && adb start-server` to restart ADB

### Connection Fails

1. Check that the OpenMirror server is running on the device
2. Ensure port 7100 is not blocked by firewall
3. Reconnect the USB cable and retry

## Security

Every session is end-to-end encrypted with X25519 + ChaCha20-Poly1305; there is
no plaintext mode. The adversary-to-mitigation model — covering USB and LAN
sessions, per-OS key storage (including the Linux Secret Service caveat),
pairing/SAS, the loopback helper token, file paths, and planned relay
assumptions — is in [docs/security-model.md](docs/security-model.md). Report
vulnerabilities per [SECURITY.md](SECURITY.md).

## Architecture

| Path | Purpose |
|------|---------|
| `crates/core` | Shared Rust library: crypto, protocol, transport, local settings store |
| `crates/desktop` | Tauri desktop app (video render + input injection) |
| `android-server/` | Kotlin server APK (capture + encode + stream) |

## License

Full texts: [`LICENSE`](LICENSE) (Apache-2.0) and [`LICENSE-AGPL`](LICENSE-AGPL) (AGPL-3.0); scope summary in [`NOTICE`](NOTICE).

- Core crates (`crates/core`, `crates/desktop`): **Apache 2.0**
- Android server (`android-server/`): **Apache 2.0**
- Relay server (`relay-server/`, planned per `docs/TRD`): **AGPL-3.0**
