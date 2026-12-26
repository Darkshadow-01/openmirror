# Phase 3 — Desktop Expansion Matrix (Windows, Ubuntu, Arch Linux)

Status: **Packaging manifests, release scripts, signed-APK staging, dynamic FFmpeg bundling and release workflow gates implemented and validated locally on Linux; target-OS installer builds, signing/notarization, packaged smoke tests and hardware verification remain pending on their runners/devices (see §5).**

## 1. Platform Matrix

| OS | Package Format | GPU Decode / Surface | Keychain | Notifications | Audio |
|---|---|---|---|---|---|
| **Fedora Kinoite** (Phase A) | Flatpak + udev rule | VAAPI / Vulkan | KWallet (`kwalletd6`) | XDG Portal / KDE | PipeWire |
| **Ubuntu 22.04 / 24.04+** | `.deb` + Flatpak + AppImage | VAAPI / NVDEC | GNOME Keyring (`libsecret`) | XDG Portal / GNOME | PipeWire / PulseAudio |
| **Arch Linux** | `PKGBUILD` / AUR | VAAPI / Vulkan | Secret Service / KWallet | XDG Portal | PipeWire |
| **Windows 10 / 11** | MSI / NSIS / `winget` | D3D11VA / D3D12 | Credential Manager | WinRT Toasts | WASAPI (`cpal`) |
| **macOS 12+** | `.dmg` | VideoToolbox / Metal | Keychain | UserNotifications | CoreAudio |

## 2. Release Packaging (Signed APK + Dynamic FFmpeg)

Release builds must link FFmpeg **dynamically** (`--features "gpu,ffmpeg"`; LGPL 2.1
compatibility — do not enable static linking). Every release script stages the
signed Android release APK into `crates/desktop/release-resources/` (gitignored)
first, builds the desktop app with FFmpeg enabled, and runs
`openmirror-desktop --release-smoke <resource-dir>` against the packaged layout.
The smoke check verifies the `video` capability, locates the bundled APK under
`resource_dir()/android/server-apk.apk`, and performs a real software H.264 decode.

| Target | Recipe | Build command (on target OS) | Status here |
|---|---|---|---|
| Signed Android release APK | `android-server/build-apk.sh release` | `OPENMIRROR_ANDROID_KEYSTORE=/path/keystore.jks OPENMIRROR_ANDROID_KEYSTORE_PASSWORD=… OPENMIRROR_ANDROID_KEY_ALIAS=… OPENMIRROR_ANDROID_KEY_PASSWORD=… bash android-server/build-apk.sh release` | Release signing config + `apksigner verify` gate present; JDK/Android SDK build pending |
| Stage signed APK | `scripts/stage-release-resources.sh <apk>` | `scripts/stage-release-resources.sh <signed-release-apk>` | Shell gate + layout checks |
| Linux `.deb` + AppImage | `packaging/linux/build-release.sh` | `scripts/stage-release-resources.sh <apk> && packaging/linux/build-release.sh` | Wire checks; Ubuntu 22.04/FFmpeg-dev runner pending |
| Ubuntu `.deb` only | `packaging/linux/build-deb.sh` | `cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"` then stage APK and `packaging/linux/build-deb.sh 0.2.0` | `bash -n` + layout/dep checks; `dpkg-deb`/`patchelf` pending |
| Portable AppImage (manual) | `packaging/linux/build-appimage.sh` | same binary + staged APK + `packaging/linux/stage-ffmpeg.sh` then `packaging/linux/build-appimage.sh 0.2.0` | `bash -n`; `appimagetool` pending |
| Linux Flatpak | `packaging/linux/flatpak/dev.openmirror.desktop.yml` | build frontend + `cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"`, stage APK + `packaging/linux/stage-ffmpeg.sh target/release/openmirror-desktop`, then `flatpak-builder --user --install --force-clean build-flatpak packaging/linux/flatpak/dev.openmirror.desktop.yml` | Manifest validated (id, sources, YAML); `flatpak-builder` pending |
| Arch PKGBUILD | `packaging/linux/arch/PKGBUILD` (+ `openmirror.install`) | stage signed APK, export `OPENMIRROR_RELEASE_APK=<absolute staged APK path>`, then `(cd packaging/linux/arch && makepkg -si)` | `bash -n` + VCS/dependency checks; `makepkg` pending |
| macOS `.dmg` | `packaging/macos/build-dmg.sh` | stage APK, `brew install ffmpeg`, then `packaging/macos/build-dmg.sh aarch64-apple-darwin` (or `x86_64-apple-darwin` on an Intel runner) | `bash -n`; macOS/Xcode pending |
| Windows MSI + NSIS + winget | `packaging/windows/build-release.ps1` | stage APK, ensure `VCPKG_ROOT`/`VCPKG_INSTALLATION_ROOT` has bootstrapped vcpkg, then `pwsh packaging/windows/build-release.ps1` | Script wiring checked; Windows/vcpkg pending |

Linux packaging naming is aligned on the Tauri identifier `dev.openmirror.desktop`:
desktop entry `dev.openmirror.desktop.desktop`, icon `dev.openmirror.desktop.{png,svg}`
(`Icon=dev.openmirror.desktop`), and every Linux package installs the seat-scoped
udev rule `51-openmirror-android.rules` (`TAG+="uaccess"`, never `0666`). The
bundled APK lives under `BUNDLED_APK_REL` (`android/server-apk.apk`) in each
`resource_dir()`: `/usr/lib/OpenMirror/` (deb/Arch),
`/app/lib/OpenMirror/` (Flatpak), `$APPDIR/usr/lib/OpenMirror/` (AppImage),
`Contents/Resources/` (macOS), or the executable directory (Windows).

Arch is a VCS package (`openmirror-git`): `source=("git+…")`, `pkgver()` derived
from `git describe` (static `pkgver=0.2.0` is the fallback), builds in makepkg's
`$srcdir` and links `--locked` against the committed `Cargo.lock`. It depends on
`ffmpeg` at runtime (same for `.deb`).

Release additions in `packaging/linux/build-release.sh`, `packaging/macos/build-dmg.sh`
and `packaging/windows/build-release.ps1` all verify the signed APK is staged,
build with `--features "gpu,ffmpeg"`, and run `--release-smoke` on the packaged
binary/layout. macOS stages Homebrew FFmpeg dylibs + full dependency closure
(resolving `@rpath`/`@loader_path` references, Bash 3.2 compatible) into
`bundle.macOS.frameworks` with `@rpath` install names; Windows stages dynamically
linked vcpkg `x64-windows` FFmpeg DLLs beside the executable; Linux `.deb`,
AppImage and Flatpak bundle the staged FFmpeg shared libraries (the `.deb` binary
gets a `$ORIGIN/../lib/OpenMirror/ffmpeg` RUNPATH, and release `.deb`/AppImage is
built on Ubuntu 22.04 for the widest supported glibc baseline). Arch links the
rolling distro `ffmpeg` package.

## 3. Reproducible Release Checklist

- `release.yml` (tag `v*`) runs: `android-apk` (builds and verifies the signed
  release APK from `OPENMIRROR_ANDROID_KEYSTORE_BASE64`,
  `OPENMIRROR_ANDROID_KEYSTORE_PASSWORD`, `OPENMIRROR_ANDROID_KEY_ALIAS`,
  `OPENMIRROR_ANDROID_KEY_PASSWORD`) → per-OS `build` matrix (stages the APK,
  builds with FFmpeg, runs packaged smoke checks) → `publish` (collects installers,
  writes `dist/SHA256SUMS`, creates/updates the draft release and uploads assets).
- Publishing a draft is a separate gated step: `scripts/publish-release.sh <tag>`
  runs `scripts/release-gate.sh` and refuses to un-draft unless every row in
  `docs/RELEASE_GATE.md` is green or explicitly excepted.
- Or run locally per OS after `scripts/stage-release-resources.sh <signed-apk>`:
  - Linux: `packaging/linux/build-release.sh` (Ubuntu 22.04 runner; raw binary + `.deb` + AppImage smoke)
  - macOS: `packaging/macos/build-dmg.sh <target>` (packaged `.app` smoke)
  - Windows: `packaging/windows/build-release.ps1` (raw + MSI-extracted + NSIS-installed smoke)
- Generate/verify SHA-256 checksums for every release asset:
  ```bash
  scripts/generate-checksums.sh dist   # writes dist/SHA256SUMS, verifies with sha256sum -c
  ```
- Populate `InstallerSha256` in `packaging/windows/dev.openmirror.OpenMirror.yaml`
  from the tagged release artifact before submitting to `winget-pkgs`:
  ```bash
  scripts/update-winget-manifest.sh 0.2.0 dist/OpenMirror_0.2.0_x64_en-US.msi
  ```
  The checked-in manifest keeps an explicit `PENDING (not publishable)`
  placeholder SHA until this runs.
- Bundle `packaging/linux/udev/51-openmirror-android.rules` in `.deb` and Arch packages (`uaccess` seat tag — never world-writable `0666`).
- On Linux Wayland + NVIDIA setups experiencing WebKitGTK DMA-BUF artifacts, document `WEBKIT_DISABLE_DMABUF_RENDERER=1` fallback.
- On Windows LAN mode, prompt users to allow private-network inbound **UDP `7200`** (QUIC) and **UDP `5353`** (mDNS).

## 4. CI Matrix

| Gate | Workflow / job | Notes |
|---|---|---|
| `cargo fmt --check` | `build.yml` → `check` | Linux |
| `cargo clippy --workspace --all-targets -- -D warnings` | `build.yml` → `check` | Frontend built first for Tauri codegen |
| `cargo test --workspace` | `build.yml` → `test` | ubuntu / windows / macos |
| Desktop FFmpeg feature tests | `build.yml` → `desktop-ffmpeg` | Ubuntu + ffmpeg dev libs; compiles and runs `--features ffmpeg` tests (hardware decode stays device-pending, no compile-only leg) |
| `cargo audit` | `build.yml` → `audit` | Advisory ignores synced with `deny.toml` |
| Native keyring round-trip | `build.yml` → `keyring-native` | Secret Service under `dbus-run-session` |
| Integration tests (`cargo test --test '*'`) | `test.yml` → `integration` | Linux |
| `cargo deny check` | `test.yml` → `deny` | Licenses + advisories |
| Frontend typecheck (`npm run lint` = `tsc --noEmit`) + Playwright | `test.yml` → `frontend` | Chromium |
| Cross-language vectors | `test.yml` → `vectors` | Rust regenerates/verifies golden vectors + `android_wire_contract` + `crypto_tests`; `git diff --exit-code` on `crypto-vectors.json` |
| Latency bench (`cargo bench -p openmirror-core --bench latency -- --quick`) | `test.yml` → `bench` | Desktop bench remains local-only (see `docs/compatibility.md`) |
| Android debug APK compile (`:server-apk:assembleDebug`) + JVM unit tests (`:server-apk:testDebugUnitTest`) | `android.yml` → `unit-tests` | JDK 17, Android SDK, path-filtered |
| Packaging manifests + release scripts + version pins + udev rule + release wiring | `packaging.yml` → `manifests` | `scripts/check-packaging.sh` (also `scripts/check.sh packaging`) |
| Checksum generation / tamper detection | `packaging.yml` → `checksums` | `scripts/generate-checksums.sh` over fixture artifacts |
| Release build (signed APK + per-OS installers + smoke + draft checksums) | `release.yml` → `android-apk`, `build`, `publish` | Tag `v*`; requires Android signing secrets; desktop signing/notarization secrets still pending |

Local aggregate: `scripts/check.sh [fmt clippy test ffmpeg frontend android audit deny packaging]`
(or `scripts/check.sh all`).

## 5. Pending Target-OS Verification

Everything below needs a toolchain this Linux host does not have (as of 2026-12-25:
no `dpkg-deb`, `flatpak-builder`, `makepkg`, JDK/Android SDK, FFmpeg dev headers,
Wix/`cargo-wix`, vcpkg, or macOS/Xcode). Reproduce on the target OS or the matching
CI runner:

1. **Signed Android release APK** (JDK 17 + Android SDK; keystore never committed):
   ```bash
   OPENMIRROR_ANDROID_KEYSTORE=/path/release.jks \
   OPENMIRROR_ANDROID_KEYSTORE_PASSWORD=… \
   OPENMIRROR_ANDROID_KEY_ALIAS=… \
   OPENMIRROR_ANDROID_KEY_PASSWORD=… \
   bash android-server/build-apk.sh release
   APKSIGNER=<sdk>/build-tools/<ver>/apksigner \
     "$APKSIGNER" verify --verbose android-server/server-apk/build/outputs/apk/release/server-apk-release.apk
   scripts/stage-release-resources.sh android-server/server-apk/build/outputs/apk/release/server-apk-release.apk
   ```
2. **Linux `.deb` + AppImage release** (Ubuntu 22.04 runner with FFmpeg dev libs; `dpkg-deb`; `patchelf` for standalone `build-deb.sh`):
   ```bash
   packaging/linux/build-release.sh
   ```
   Confirm `.deb` `Depends` includes `ffmpeg` and `libasound2 | libasound2t64`,
   the binary RUNPATH is `$ORIGIN/../lib/OpenMirror/ffmpeg`, bundled FFmpeg
   shared libs + APK install under `/usr/lib/OpenMirror/`, and `--release-smoke`
   succeeds on the raw binary, extracted `.deb` and extracted AppImage.
3. **Flatpak** (Fedora / Linux with `flatpak-builder`):
   ```bash
   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
   packaging/linux/stage-ffmpeg.sh target/release/openmirror-desktop
   flatpak-builder --user --install --force-clean build-flatpak packaging/linux/flatpak/dev.openmirror.desktop.yml
   flatpak run dev.openmirror.desktop
   ```
4. **Arch PKGBUILD** (Arch with `base-devel`; staged signed APK required):
   ```bash
   scripts/stage-release-resources.sh <signed-release-apk>
   export OPENMIRROR_RELEASE_APK="$PWD/crates/desktop/release-resources/android/server-apk.apk"
   (cd packaging/linux/arch && makepkg -si)
   ```
   `makepkg` clones `source=("git+…")`, so the ignored staged APK is passed via
   the absolute `OPENMIRROR_RELEASE_APK` path instead of relying on the clone.
5. **Windows MSI + NSIS + winget** (Windows + Rust/Node + vcpkg):
   ```powershell
   pwsh packaging/windows/build-release.ps1
   # after draft publication:
   scripts/update-winget-manifest.sh 0.2.0 dist/OpenMirror_0.2.0_x64_en-US.msi
   ```
   Desktop signing/notarization secrets are not configured yet; the raw,
   MSI-extracted and NSIS-installed smoke checks run on the runner and must pass
   before publishing.
6. **macOS `.dmg`** (macOS 12+ with Xcode CLT + `brew install ffmpeg`):
   ```bash
   packaging/macos/build-dmg.sh aarch64-apple-darwin   # or x86_64-apple-darwin on Intel
   ```
   Confirm `Contents/Frameworks` contains the staged `@rpath` dylibs and
   `--release-smoke` passes on the `.app` binary. Sign with a Developer ID
   Application certificate and notarize via `xcrun notarytool` before publishing
   checksums.

Local verification already run: desktop library tests (121 passed), frontend
typecheck/build and full Playwright suite (141 passed), repeated DPR validation
(40 passed across 5 repeats), plus `scripts/check-packaging.sh`.
