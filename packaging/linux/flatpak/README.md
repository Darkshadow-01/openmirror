# OpenMirror on Fedora Kinoite (Immutable Desktop)

Fedora Kinoite uses a read-only `rpm-ostree` root filesystem with KDE Plasma on Wayland. Run OpenMirror as a Flatpak to avoid layering build or runtime libraries onto the host OS.

## 1. Non-root Android USB access

Install the udev rule once so ADB can access your Android device over USB without root:

```bash
sudo cp packaging/linux/udev/51-openmirror-android.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

## 2. Build the Flatpak bundle (inside a Fedora Toolbox/Distrobox or CI)

```bash
cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
(cd crates/desktop && npm ci && npm run build)
flatpak-builder --user --install --force-clean build-flatpak \
  packaging/linux/flatpak/dev.openmirror.desktop.yml

# Optional single-file bundle + release checksum:
flatpak build-bundle ~/.local/share/flatpak/repo OpenMirror.flatpak dev.openmirror.desktop
mkdir -p dist && mv OpenMirror.flatpak dist/
scripts/generate-checksums.sh dist
```

Manifest source paths are resolved relative to `packaging/linux/flatpak/`; the
binary path points at the repo-root `target/release/openmirror-desktop`
(validated by `scripts/check-packaging.sh`). The Flatpak ships the app only —
install the host udev rule below separately (Flatpak's USB sandbox is
documented as a known limitation).

## 3. Wayland, VAAPI & NVIDIA notes

- **AMD / Intel**: VAAPI hardware decode and Vulkan presentation work out of the box with Mesa drivers inside the Flatpak runtime.
- **NVIDIA on Wayland**: If WebKitGTK surfaces rendering artifacts on older NVIDIA drivers, launch with:
  ```bash
  WEBKIT_DISABLE_DMABUF_RENDERER=1 flatpak run dev.openmirror.desktop
  ```
- **Keychain**: Long-term identity keys are stored in KWallet via `org.kde.kwalletd6` / `org.freedesktop.secrets`. Never stored in SQLite.
