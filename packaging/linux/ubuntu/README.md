# OpenMirror on Ubuntu (22.04 / 24.04+)

## Recommended Install Options
1. **Flatpak** (`packaging/linux/flatpak/dev.openmirror.desktop.yml`) — sandboxed, zero host dependency drift.
2. **Debian Package (`.deb`)** — built via `packaging/linux/build-deb.sh`:
   ```bash
   sudo apt install patchelf
   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
   scripts/stage-release-resources.sh <signed-release-apk>
   ./packaging/linux/build-deb.sh 0.2.0
   sudo apt install ./target/openmirror_0.2.0_amd64.deb
   ```

   The `.deb` declares `ffmpeg` and `libasound2 | libasound2t64` runtime
   dependencies and installs the app binary (with a bundled-FFmpeg RUNPATH),
   staged FFmpeg shared libraries under `/usr/lib/OpenMirror/ffmpeg/`,
   `dev.openmirror.desktop` desktop entry + icon, the signed server APK under
   `/usr/lib/OpenMirror/android/server-apk.apk`, and the seat-scoped udev rule
   (`TAG+="uaccess"`, never `0666`) to `/usr/lib/udev/rules.d/`. For the full
   `.deb` + AppImage release build with smoke tests, run
   `packaging/linux/build-release.sh` on Ubuntu 22.04 (the release workflow does).
   For release checksums:
   ```bash
   mkdir -p dist && cp target/openmirror_0.2.0_amd64.deb dist/
   scripts/generate-checksums.sh dist    # writes dist/SHA256SUMS
   ```

## Graphics, Keychain & Audio
- **GPU Decode**: Install `intel-media-va-driver` (Intel) or `mesa-va-drivers` (AMD); NVIDIA uses NVDEC/VAAPI fallback.
- **Wayland Portals**: GNOME Desktop notifications and file pickers use XDG portals automatically.
- **Keychain**: Identity private keys live in GNOME Keyring via Secret Service (`libsecret`).
- **Audio**: Opus playback uses PipeWire/PulseAudio transparently.
