# OpenMirror on Windows 10 / 11

## Hardware Acceleration & Rendering
- **Video Decode**: D3D11VA via FFmpeg (`--features ffmpeg`) with automatic software fallback.
- **GPU Presentation**: `wgpu` D3D12 backend for zero-copy/low-latency presentation.
- **Keychain**: Long-term X25519 identity private key stored in **Windows Credential Manager** (never in SQLite).
- **Notifications**: Native Windows toast notifications (WinRT / Tauri notification portal).

## Local Firewall (Wireless LAN Mode)
For mDNS discovery and encrypted QUIC LAN mirroring on private networks:
- Allow inbound **UDP `7200`** (QUIC mirror & continuity transport).
- Allow inbound **UDP `5353`** (mDNS `_openmirror._tcp.local` discovery).

## Building the Release MSI Installer
On Windows with Node 20, Rust MSVC, and a bootstrapped vcpkg (`VCPKG_ROOT` or
`VCPKG_INSTALLATION_ROOT`), after staging the signed Android release APK
(`bash scripts/stage-release-resources.sh <signed-release-apk>` from Git Bash
or WSL):

```powershell
pwsh packaging/windows/build-release.ps1
```

The script installs/uses vcpkg `ffmpeg:x64-windows`, stages the FFmpeg DLL
closure beside the executable, builds with `--features "gpu,ffmpeg"` and the
release config (`android/server-apk.apk` resource), produces MSI + NSIS
installers, and runs `--release-smoke` on the raw binary, the MSI-extracted
layout, and a silent NSIS install layout. Installers are copied to `dist/`; the release workflow generates
`SHA256SUMS`. Desktop code signing remains pending until signing secrets are
configured.

## Publishing the winget Manifest
The checked-in `dev.openmirror.OpenMirror.yaml` deliberately carries a
`PENDING (not publishable)` placeholder `InstallerSha256`. After the tagged
release publishes the MSI, inject the real version/URL/SHA-256 and commit the
result for the `winget-pkgs` PR:

```bash
scripts/update-winget-manifest.sh 0.2.0 dist/OpenMirror_0.2.0_x64_en-US.msi
git diff packaging/windows/dev.openmirror.OpenMirror.yaml   # review version + SHA
```

`scripts/check-packaging.sh` (CI: `packaging.yml`) validates the manifest and
exercises the injection script on a temp copy, so a bad SHA format or stale
placeholder fails the build.
