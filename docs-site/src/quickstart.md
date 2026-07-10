# Quick Start

## Prerequisites

- **Android Device**: USB debugging enabled (Settings → Developer Options)
- **Desktop App**: Download from [releases](https://github.com/openmirror/openmirror/releases)

## Installation

### macOS

1. Download the `.dmg` file from releases
2. Open the `.dmg` and drag OpenMirror to Applications
3. For iOS USB: Install Xcode (provides usbmuxd)

### Windows

1. Download the `.msi` installer from releases
2. Run the installer
3. For iOS USB: Install [Apple Mobile Device Support](https://support.apple.com/kb/DL988)

### Linux

1. Install dependencies:

```bash
# Ubuntu/Debian
sudo apt install usbmuxd ffmpeg

# Arch
sudo pacman -S usbmuxd ffmpeg

# Fedora
sudo dnf install usbmuxd ffmpeg
```

2. Download the AppImage from releases:

```bash
chmod +x OpenMirror-*.AppImage
./OpenMirror-*.AppImage
```

3. For iOS USB, ensure usbmuxd is running:

```bash
sudo systemctl enable --now usbmuxd
```

## Connecting Your Device

### Android (USB)

1. Connect your Android device via USB
2. Enable USB debugging if prompted
3. Your device should appear in the device list
4. Click **Mirror** to start mirroring

### Android (WiFi)

1. Ensure your device is on the same network as your desktop
2. Click **WiFi Discover** or wait for automatic discovery
3. Click **Mirror** on the discovered device

### iOS (USB)

1. Connect your iOS device via USB
2. Open the OpenMirror app on your iOS device
3. Your device should appear in the device list
4. Click **Mirror** to start mirroring

### iOS (WiFi)

1. Open the OpenMirror app on your iOS device
2. Ensure your device is on the same network
3. Your device should appear in the device list
4. Click **Mirror** to start mirroring

## Troubleshooting

See [Troubleshooting](./troubleshooting.md) for common issues.
