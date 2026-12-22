# Phase 3 — Desktop Expansion Matrix (Windows, Ubuntu, Arch Linux)

Status: **Packaging manifests, release scripts, udev rules and CI gates implemented and validated on Linux (frontend typecheck + Playwright also verified locally); native binary/installer compilation and signing run on target OSes / CI runners (pending — see §5)**

## 1. Platform Matrix

| OS | Package Format | GPU Decode / Surface | Keychain | Notifications | Audio |
|---|---|---|---|---|---|
| **Fedora Kinoite** (Phase A) | Flatpak + udev rule | VAAPI / Vulkan | KWallet (`kwalletd6`) | XDG Portal / KDE | PipeWire |
| **Ubuntu 22.04 / 24.04+** | `.deb` + Flatpak | VAAPI / NVDEC | GNOME Keyring (`libsecret`) | XDG Portal / GNOME | PipeWire / PulseAudio |
| **Arch Linux** | `PKGBUILD` / AUR | VAAPI / Vulkan | Secret Service / KWallet | XDG Portal | PipeWire |
| **Windows 10 / 11** | MSI / `winget` | D3D11VA / D3D12 | Credential Manager | WinRT Toasts | WASAPI (`cpal`) |

## 2. Packaging Recipes

| Target | Recipe | Build command (on target OS) | Status here |
|---|---|---|---|
| Linux Flatpak | `packaging/linux/flatpak/dev.openmirror.desktop.yml` | `flatpak-builder --user --install --force-clean build-flatpak packaging/linux/flatpak/dev.openmirror.desktop.yml` | Manifest validated (id, sources, YAML); `flatpak-builder` pending |
| Ubuntu `.deb` | `packaging/linux/build-deb.sh` | `cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"` then `packaging/linux/build-deb.sh 0.2.0` | `bash -n` + layout checks; `dpkg-deb` pending |
| Arch PKGBUILD | `packaging/linux/arch/PKGBUILD` (+ `openmirror.install`) | `cd packaging/linux/arch && makepkg -si` | `bash -n` + VCS-source checks; `makepkg` pending |
| Windows MSI + winget | `packaging/windows/README.md` + `packaging/windows/dev.openmirror.OpenMirror.yaml` | `npm run tauri build -- --bundles msi` (in `crates/desktop`) | Manifest/YAML validated; MSI build + SHA injection pending the release artifact |
| macOS `.dmg` | `packaging/macos/build-dmg.sh` | `packaging/macos/build-dmg.sh [aarch64-apple-darwin\|x86_64-apple-darwin]` | `bash -n`; macOS/Xcode pending |

Linux packaging naming is aligned on the Tauri identifier `dev.openmirror.desktop`:
desktop entry `dev.openmirror.desktop.desktop`, icon `dev.openmirror.desktop.{png,svg}`
(`Icon=dev.openmirror.desktop`), and every Linux package installs the seat-scoped
udev rule `51-openmirror-android.rules` (`TAG+="uaccess"`, never `0666`).

Arch is a VCS package (`openmirror-git`): `source=("git+…")`, `pkgver()` derived
from `git describe` (static `pkgver=0.2.0` is the fallback), builds in makepkg's
`$srcdir` and links `--locked` against the committed `Cargo.lock`.

## 3. Reproducible Release Checklist

- Generate SHA-256 checksums for every `.msi`, `.deb`, `.dmg`, AppImage, Flatpak bundle, and Arch package archive:
  ```bash
  scripts/generate-checksums.sh dist   # writes dist/SHA256SUMS, verifies with sha256sum -c
  ```
  `release.yml` runs this automatically on the draft release assets after all four platform bundles upload.
- Populate `InstallerSha256` in `packaging/windows/dev.openmirror.OpenMirror.yaml` from the tagged release artifact before submitting to `winget-pkgs`:
  ```bash
  scripts/update-winget-manifest.sh 0.2.0 dist/OpenMirror_0.2.0_x64_en-US.msi
  ```
  This rewrites `PackageVersion`, `InstallerUrl` and the quoted 64-hex `InstallerSha256`
  and removes the `PENDING` marker. The checked-in manifest keeps an explicit
  `PENDING (not publishable)` placeholder SHA until this runs.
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
| Packaging manifests + release scripts + version pins + udev rule | `packaging.yml` → `manifests` | `scripts/check-packaging.sh` (also `scripts/check.sh packaging`) |
| Checksum generation / tamper detection | `packaging.yml` → `checksums` | `scripts/generate-checksums.sh` over fixture artifacts |
| Draft release checksums | `release.yml` → `checksums` | After all platform bundles upload on a `v*` tag |

Local aggregate: `scripts/check.sh [fmt clippy test ffmpeg frontend android audit deny packaging]`
(or `scripts/check.sh all`).

## 5. Pending Target-OS Verification

Everything below needs a toolchain this Linux host does not have (as of 2026-12-20:
no `dpkg-deb`, `flatpak-builder`, `makepkg`, JDK/Android SDK, Wix/`cargo-wix`,
or macOS/Xcode). Reproduce on the target OS or the matching CI runner:

1. **Flatpak** (Fedora / Linux with `flatpak-builder`):
   ```bash
   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
   (cd crates/desktop && npm ci && npm run build)
   flatpak-builder --user --install --force-clean build-flatpak packaging/linux/flatpak/dev.openmirror.desktop.yml
   flatpak run dev.openmirror.desktop
   ```
2. **`.deb`** (Ubuntu 22.04/24.04 with `dpkg-deb`):
   ```bash
   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
   packaging/linux/build-deb.sh 0.2.0
   sudo apt install ./target/openmirror_0.2.0_amd64.deb
   ```
   Confirm `/usr/lib/udev/rules.d/51-openmirror-android.rules` installs and `udevadm control --reload-rules && udevadm trigger` grants seat access without root.
3. **Arch PKGBUILD** (Arch with `base-devel`):
   ```bash
   cd packaging/linux/arch && makepkg -si
   ```
4. **Windows MSI + winget** (Windows + Rust/Node):
   ```powershell
   cd crates/desktop; npm ci; npm run tauri build -- --bundles msi
   # then, from the repo root with the produced MSI:
   scripts/update-winget-manifest.sh 0.2.0 <path-to>/OpenMirror_0.2.0_x64_en-US.msi
   ```
   Signing/notarization secrets are not configured yet (see `release.yml` notes).
5. **macOS `.dmg`** (macOS 12+ with Xcode CLT):
   ```bash
   packaging/macos/build-dmg.sh aarch64-apple-darwin
   ```
   Sign with a Developer ID Application certificate and notarize via `xcrun notarytool` before publishing checksums.
6. **Gradle Android debug APK + unit tests**: `cd android-server && ./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest` (JDK 17 + Android SDK).

The frontend gates are not blocked on target OSes and were run locally on the
merged tree: `cd crates/desktop && npm ci && npm run lint && npm run build &&
npx playwright test --workers=1` → 91 passed. CI runs the same suite (with
Chromium install) in `test.yml` → `frontend`.
