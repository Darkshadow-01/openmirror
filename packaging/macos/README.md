# OpenMirror on macOS (12+)

## Hardware Acceleration & System Integration
- **Video Decode**: Apple **VideoToolbox** via FFmpeg (`--features ffmpeg`) with low-latency zero-reorder decode.
- **GPU Presentation**: `wgpu` **Metal** backend for crisp native bezel compositing.
- **Keychain**: Long-term X25519 identity private key stored in **macOS Keychain** (never in SQLite).
- **Notifications**: Native macOS `UserNotifications`.

## Building & Signing `.dmg`
On a macOS host with Xcode Command Line Tools and Homebrew FFmpeg:

```bash
scripts/stage-release-resources.sh <signed-release-apk>
brew install ffmpeg   # if not already installed
packaging/macos/build-dmg.sh aarch64-apple-darwin   # or x86_64-apple-darwin on Intel
```

The script stages the FFmpeg dylib closure with `@rpath` install names into
`crates/desktop/release-resources/macos`, builds with `--features "gpu,ffmpeg"`,
embeds the dylibs in `Contents/Frameworks`, copies the `.dmg` into `dist/`, and
runs `--release-smoke` against the packaged `.app`. It does **not** write
`SHA256SUMS`; run `scripts/generate-checksums.sh dist` after the installers are
collected (the release workflow does this in its `publish` job). Builds are
unsigned until signing secrets exist. For public distribution, sign with a
Developer ID Application certificate, notarize via `xcrun notarytool` and
regenerate `dist/SHA256SUMS` before publishing.
