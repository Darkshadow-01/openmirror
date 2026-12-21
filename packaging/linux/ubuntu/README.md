# OpenMirror on Ubuntu (22.04 / 24.04+)

## Recommended Install Options
1. **Flatpak** (`packaging/linux/flatpak/dev.openmirror.desktop.yml`) — sandboxed, zero host dependency drift.
2. **Debian Package (`.deb`)** — built via `packaging/linux/build-deb.sh`:
   ```bash
   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
   ./packaging/linux/build-deb.sh 0.2.0
   sudo apt install ./target/openmirror_0.2.0_amd64.deb
   ```

   The `.deb` installs the app binary, `dev.openmirror.desktop` desktop entry +
   icon, and the seat-scoped udev rule (`TAG+="uaccess"`, never `0666`) to
   `/usr/lib/udev/rules.d/`. For release checksums:
   ```bash
   mkdir -p dist && cp target/openmirror_0.2.0_amd64.deb dist/
   scripts/generate-checksums.sh dist    # writes dist/SHA256SUMS
   ```

## Graphics, Keychain & Audio
- **GPU Decode**: Install `intel-media-va-driver` (Intel) or `mesa-va-drivers` (AMD); NVIDIA uses NVDEC/VAAPI fallback.
- **Wayland Portals**: GNOME Desktop notifications and file pickers use XDG portals automatically.
- **Keychain**: Identity private keys live in GNOME Keyring via Secret Service (`libsecret`).
- **Audio**: Opus playback uses PipeWire/PulseAudio transparently.
