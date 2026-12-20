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

> Replace the placeholder `InstallerSha256` in `dev.openmirror.OpenMirror.yaml` with the real SHA-256 checksum generated during the tagged release before submitting to `winget-pkgs`.
