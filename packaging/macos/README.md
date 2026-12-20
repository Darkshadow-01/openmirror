# OpenMirror on macOS (12+)

## Hardware Acceleration & System Integration
- **Video Decode**: Apple **VideoToolbox** via FFmpeg (`--features ffmpeg`) with low-latency zero-reorder decode.
- **GPU Presentation**: `wgpu` **Metal** backend for crisp native bezel compositing.
- **Keychain**: Long-term X25519 identity private key stored in **macOS Keychain** (never in SQLite).
- **Notifications**: Native macOS `UserNotifications`.

## Building & Signing `.dmg`
On a macOS host with Xcode Command Line Tools:

```bash
packaging/macos/build-dmg.sh aarch64-apple-darwin   # or x86_64-apple-darwin
```

The script runs `npm ci` + `tauri build --bundles dmg`, copies the `.dmg` into
`dist/` and writes `dist/SHA256SUMS` via `scripts/generate-checksums.sh`.
Builds are unsigned until signing secrets exist. For public distribution, sign
with a Developer ID Application certificate, notarize via `xcrun notarytool`
and re-run `scripts/generate-checksums.sh dist` before publishing the checksums.
