# OpenMirror

Open-source, end-to-end encrypted screen mirroring and control for Android over USB.

**Android USB** · **E2E encrypted** · **Touch + keyboard control**

---

## Status

The current tree ships the Android-over-USB mirroring core plus the Phase 2 LAN
continuity stack, Phase 3 desktop audio, and a headless CLI v0. USB is the
default transport, and the Android LAN listener/mDNS advertisement are opt-in.
The LAN session carries clipboard, notifications, file transfer, audio, Android
encrypted video sending with desktop receive/render, end-to-end authorized
input control (desktop send over channel 3, Android receive to the shell
injector), and dynamic orientation/rotation across USB and LAN. Hardware
cross-language verification, the iOS companion, and the relay server remain
pending or deferred.

Shipped today:

- USB deploy and launch of the Android server APK over ADB
- Encrypted video streaming (X25519 + ChaCha20-Poly1305)
- SAS fingerprint verification and rejection in the desktop UI; video and audio are withheld on both sides until trust is authorized
- Loopback-only Android USB socket; opt-in LAN exposure only (`enable_lan` or a pairing URI); one active LAN session, with a second connection rejected rather than replacing it
- Stable Android X25519 identity wrapped by AndroidKeyStore, so pinned reconnects survive restarts; identity rotation is explicit
- Touch, key, keycode, scroll, Rotate, and screenshot controls, plus trusted device controls (screen off while mirroring, stay awake, power/volume keys) where the Android helper/OEM supports them (Rotate sends absolute quarter-turns over USB or LAN; device rotation updates capture/encoder dimensions, desktop frame layout, and proportional touch mapping)
- Headless `openmirror` CLI v0 ([docs/CLI.md](docs/CLI.md)): connect/disconnect/status, SAS-gated input tap/key/scroll/device (over USB), screenshot, stable `--json`, and shell completions
- Local desktop database (`app.db`) initialized with `app_settings` schema, exposed via validated `get_app_settings` / `set_app_setting` IPC commands
- Backend capability flags (`get_capabilities`) gating unimplemented features honestly (`video` only on ffmpeg builds, `control` with the LAN input path, `rotate` enabled for USB/LAN device rotation, `ios_control` off)
- Device-frame mirror view (true aspect, rounded bezel, theme backdrop)
- LAN transport: desktop QUIC peer, Android LAN server, mDNS discovery, TOFU pairing with OS-keychain pins, and live automatic USB↔LAN handoff (USB unplug falls back to a live or saved pinned LAN leg without dropping the session; USB reconnect attempts promotion; failed promotion returns to LAN; successful promotion re-keys; hardware smoke pending)
- Continuity: desktop→phone clipboard send, notification mirroring with quick reply, resumable SHA-256 file transfer, and desktop→Android LAN input control (touch, key, scroll, raw keycodes, rotate; loopback-tested, hardware verification pending)
- Audio: Opus 48 kHz desktop playback with jitter buffer, volume/mute, output-device selection, and closed-loop ABR feedback (48 kHz-only output; no resampling)
- LAN video: Android encrypted QUIC stream-1 sender from a dedicated LAN encoder with closed-loop ABR applied only to that encoder (#84), and desktop receive/render through the existing decoder/Canvas2D-or-native pipeline with strict fail-closed validation and truthful capability gating (USB mirroring unchanged)

Pending / deferred:

- Hardware verification of end-to-end LAN video, input control, and dynamic device rotation (Android sends encrypted video over QUIC stream 1 for desktop receive/render, desktop sends touch/key/scroll/raw keycodes/rotate over authorized channel 3, and Android receives/dispatches authorized control events; USB mirroring is unchanged)
- Hardware smoke verification across the OS/device matrix (`docs/PHASE_2_HARDWARE_SMOKE.md`, all rows pending), including real USB unplug/replug promotion/fallback; the 2026-12-24 host-only automated/loopback evidence and measured latency/transfer results are recorded in [`docs/PHASE_2_HARDWARE_SMOKE_RESULTS.md`](docs/PHASE_2_HARDWARE_SMOKE_RESULTS.md)
- iOS read-only companion (Swift modules only, no Xcode project yet) and the Year-2 relay server

## Mirror view

![Mirror view: device screen at true aspect inside a rounded bezel, centered over the theme backdrop](docs/screenshots/mirror-view.png)

## Requirements

### Desktop
- **OS**: Linux (X11/Wayland), macOS 12+, or Windows 10+
- **OS keychain**: the desktop identity is stored in the OS keychain; on Linux this requires Secret Service (GNOME Keyring or KWallet). If unavailable, the session fails instead of silently regenerating the TOFU identity.
- **Linux build deps**: `pkg-config`, `libasound2-dev`, `libxdo-dev`, `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libdbus-1-dev` (Debian/Ubuntu names); `patchelf` for standalone `packaging/linux/build-deb.sh`
- **ffmpeg build deps** (for `--features ffmpeg` release builds and tests): `clang`, `libclang-dev`, `libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libswscale-dev`, `libswresample-dev`, `libavfilter-dev`, `libavdevice-dev` (Debian/Ubuntu names). If ffmpeg lives in a non-system prefix, set `FFMPEG_DIR`, `LIBRARY_PATH`, `LD_LIBRARY_PATH`, `LIBCLANG_PATH`, and `BINDGEN_EXTRA_CLANG_ARGS` as needed.
- **ADB**: Android Platform Tools (`adb`) installed and in PATH. Wireless debugging pairing requires a platform-tools build with `adb pair` (the one bundled with Android Studio / current SDK Platform Tools).
- **Rust**: stable toolchain (pinned in `rust-toolchain.toml`)
- **Node.js**: 20+ for building the desktop frontend and running Playwright

### Android build and tests
- **JDK 17** (`JAVA_HOME` pointing at the JDK 17 install)
- **Android SDK** (`ANDROID_HOME` set; compileSdk 34)
- **Device** with USB debugging enabled, Android 6.0+ (API 23+)

Run `./scripts/check.sh` for local checks mirroring CI (see [CONTRIBUTING.md](./CONTRIBUTING.md)).

## Installation

### Pre-built Binaries

No stable release has been published yet. On a `v*` tag,
`.github/workflows/release.yml` builds a signed Android server APK from release
secrets, bundles it with dynamically linked FFmpeg into each desktop installer,
runs the packaged `--release-smoke` check (capability, APK lookup, real H.264
software decode), writes `SHA256SUMS`, and attaches everything to a **draft**
GitHub release for review. Desktop code signing/notarization secrets are still
pending, so review installers and signing status before publishing.

| Platform | Package |
|----------|---------|
| macOS | `.dmg` |
| Windows | `.msi` / `.nsis` |
| Linux | `.AppImage`, `.deb` |

Until then, build from source. Release packaging recipes and target-OS
verification steps live in [docs/PHASE_3_DESKTOP_PACKAGING.md](docs/PHASE_3_DESKTOP_PACKAGING.md).

### Build from Source

```bash
# Build the desktop app (FFmpeg is dynamically linked; requires the ffmpeg build deps)
cargo build --release -p openmirror-desktop --features "gpu,ffmpeg"

# Build the Android server APK (debug: android-server/server-apk/build/outputs/apk/debug/)
cd android-server && bash build-apk.sh debug
# Signed release APK for installer staging (keystore env vars required):
# bash build-apk.sh release
```

## Quick Start

1. Connect your Android device via USB with USB debugging enabled
2. Launch the desktop app
3. Connect to the device; the app deploys and launches the server APK over ADB
4. Grant screen capture permission on the device
5. Verify the SAS fingerprint shown on both sides, then control the device from the desktop

### Wireless first setup (Android 11+, no USB cable)

1. Put the phone and desktop on the same Wi-Fi network (not a guest or AP-isolated SSID)
2. On the phone: **Settings → Developer options → Wireless debugging** → enable it, then **Pair device with pairing code**. Note the IP address, the pairing port, the 6-digit pairing code, and the **IP address & Port** shown on the main Wireless debugging screen.
3. In the desktop Connect popover, open **Wireless debugging (Android 11+)**, enter the IP address, pairing port, pairing code, and connect port, then choose **Pair & connect**
4. The desktop runs `adb pair`, `adb connect`, and deploys/launches the server APK through the same ADB forward and encrypted session path as USB. Grant screen capture permission and verify the SAS as usual.

Limitations: the pairing code dialog must stay open while pairing and codes change each time it opens; pairing and connect ports differ; discovery is manual (no QR or mDNS auto-detection of the ports); Android 10 and older have no pairing-code flow and still need USB. Wireless ADB's own control channel is not encrypted, but OpenMirror app traffic still uses the normal E2E-encrypted transport. To revoke trust, disable Wireless debugging or tap **Forget** on the phone's Wireless debugging screen.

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

### Wireless Debugging Pairing Fails

- **"pairing code was rejected"**: reopen **Pair device with pairing code** and use the fresh 6-digit code; the old one expired.
- **"phone unreachable"**: verify both devices are on the same non-isolated Wi-Fi and the pairing dialog is still open; check the IP address and pairing port.
- **"could not connect"**: use the **IP address & Port** from the main Wireless debugging screen as the connect port (it differs from the pairing port), and make sure Wireless debugging stays enabled.
- **"ADB is not installed"**: install Android Platform Tools and ensure `adb` is on PATH, then retry.
- **"does not support `adb pair`"**: update Android SDK Platform Tools (the `adb` bundled with current Android Studio); older builds lack `adb pair`.
- A failed pair or connect stores no OpenMirror trust state; fix the input and retry.

## Security

Every session is end-to-end encrypted with X25519 + ChaCha20-Poly1305; there is
no plaintext mode. USB binds loopback only; LAN exposure is opt-in. Android
keeps a stable device identity wrapped by AndroidKeyStore (rotation is
explicit), media is withheld until trust is authorized on both sides, and a new
LAN connection cannot silently replace an active session. The
adversary-to-mitigation model — covering USB and LAN sessions, per-OS key
storage (including the Linux Secret Service caveat), pairing/SAS, the loopback
helper token, file paths, and planned relay assumptions — is in
[docs/security-model.md](docs/security-model.md). Storage and deletion details
are in [docs/Privacy_Policy.md](docs/Privacy_Policy.md). Report vulnerabilities
per [SECURITY.md](SECURITY.md).

## Architecture

| Path | Purpose |
|------|---------|
| `crates/core` | Shared Rust library: crypto, protocol, transport, local settings store |
| `crates/desktop` | Tauri desktop app (video render + input injection) |
| `crates/cli` | Headless `openmirror` CLI v0 (encrypted session, JSON output) |
| `android-server/` | Kotlin server APK (capture + encode + stream) |

Wire contract: [`docs/PROTOCOL_V0.md`](docs/PROTOCOL_V0.md) · documentation index: [`docs/README.md`](docs/README.md)

## License

Full texts: [`LICENSE`](LICENSE) (Apache-2.0) and [`LICENSE-AGPL`](LICENSE-AGPL) (AGPL-3.0); scope summary in [`NOTICE`](NOTICE).

- Core crates (`crates/core`, `crates/desktop`): **Apache 2.0**
- Android server (`android-server/`): **Apache 2.0**
- Relay server (`relay-server/`, planned per `docs/TRD`): **AGPL-3.0**
