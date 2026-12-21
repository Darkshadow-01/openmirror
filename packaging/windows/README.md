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

## Building the Signed MSI Installer
```powershell
cargo build --release -p openmirror-desktop --features "gpu,ffmpeg"
npm run tauri build -- --bundles msi
```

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
