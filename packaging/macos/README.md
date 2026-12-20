# OpenMirror on macOS (12+)

## Hardware Acceleration & System Integration
- **Video Decode**: Apple **VideoToolbox** via FFmpeg (`--features ffmpeg`) with low-latency zero-reorder decode.
- **GPU Presentation**: `wgpu` **Metal** backend for crisp native bezel compositing.
- **Keychain**: Long-term X25519 identity private key stored in **macOS Keychain** (never in SQLite).
- **Notifications**: Native macOS `UserNotifications`.

## Building & Signing `.dmg`
```bash
cargo build --release -p openmirror-desktop --features "gpu,ffmpeg"
npm run tauri build -- --bundles dmg
```

For public distribution, sign with a Developer ID Application certificate and notarize via `xcrun notarytool` before publishing SHA-256 checksums.
