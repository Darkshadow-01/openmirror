# Phase 3 — Desktop Expansion Matrix (Windows, Ubuntu, Arch Linux)

Status: **Packaging manifests, udev integration, and desktop OS profile matrix implemented; native binary compilation runs on target OSes / CI runners**

## 1. Platform Matrix

| OS | Package Format | GPU Decode / Surface | Keychain | Notifications | Audio |
|---|---|---|---|---|---|
| **Fedora Kinoite** (Phase A) | Flatpak + udev rule | VAAPI / Vulkan | KWallet (`kwalletd6`) | XDG Portal / KDE | PipeWire |
| **Ubuntu 22.04 / 24.04+** | `.deb` + Flatpak | VAAPI / NVDEC | GNOME Keyring (`libsecret`) | XDG Portal / GNOME | PipeWire / PulseAudio |
| **Arch Linux** | `PKGBUILD` / AUR | VAAPI / Vulkan | Secret Service / KWallet | XDG Portal | PipeWire |
| **Windows 10 / 11** | MSI / `winget` | D3D11VA / D3D12 | Credential Manager | WinRT Toasts | WASAPI (`cpal`) |

## 2. Reproducible Release Checklist

- Generate SHA-256 checksums for every `.msi`, `.deb`, Flatpak bundle, and Arch package archive.
- Populate `InstallerSha256` in `packaging/windows/dev.openmirror.OpenMirror.yaml` from the tagged release artifact before submitting to `winget-pkgs`.
- Bundle `packaging/linux/udev/51-openmirror-android.rules` in `.deb` and Arch packages (`uaccess` seat tag — never world-writable `0666`).
- On Linux Wayland + NVIDIA setups experiencing WebKitGTK DMA-BUF artifacts, document `WEBKIT_DISABLE_DMABUF_RENDERER=1` fallback.
- On Windows LAN mode, prompt users to allow private-network inbound **UDP `7200`** (QUIC) and **UDP `5353`** (mDNS).
