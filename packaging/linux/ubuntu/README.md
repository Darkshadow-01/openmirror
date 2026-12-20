# OpenMirror on Ubuntu (22.04 / 24.04+)

## Recommended Install Options
1. **Flatpak** (`packaging/linux/flatpak/dev.openmirror.desktop.yml`) — sandboxed, zero host dependency drift.
2. **Debian Package (`.deb`)** — built via `packaging/linux/build-deb.sh`:
   ```bash
   cargo build --release -p openmirror-desktop --features "gpu,ffmpeg"
   ./packaging/linux/build-deb.sh 0.2.0
   sudo apt install ./target/openmirror_0.2.0_amd64.deb
   ```

## Graphics, Keychain & Audio
- **GPU Decode**: Install `intel-media-va-driver` (Intel) or `mesa-va-drivers` (AMD); NVIDIA uses NVDEC/VAAPI fallback.
- **Wayland Portals**: GNOME Desktop notifications and file pickers use XDG portals automatically.
- **Keychain**: Identity private keys live in GNOME Keyring via Secret Service (`libsecret`).
- **Audio**: Opus playback uses PipeWire/PulseAudio transparently.
