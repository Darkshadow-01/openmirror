# Device Compatibility Matrix

## Tested Devices

| Device | Android | USB | WiFi | Touch | Keyboard | Scroll | Notes |
|--------|---------|-----|------|-------|----------|--------|-------|
| Samsung Galaxy S23 | 14 | ✅ | ✅ | ✅ | ✅ | ✅ | Primary dev device, WiFi via QUIC |
| Google Pixel 7 | 14 | 🔲 | 🔲 | 🔲 | 🔲 | 🔲 | Not yet tested |

## Compatibility Legend

- ✅ = Working
- ⚠️ = Partial (known issues)
- 🔲 = Not yet tested
- ❌ = Not supported

## Platform Requirements

### Desktop
- **Linux**: X11 or Wayland, ADB in PATH
- **macOS**: ADB via Homebrew (`brew install android-platform-tools`)
- **Windows**: ADB via Android SDK Platform Tools

### Android
- **Minimum SDK**: 26 (Android 8.0)
- **Target SDK**: 34 (Android 14)
- **Required Permissions**:
  - USB Debugging (for USB mode)
  - Screen Recording (for mirroring)
  - Notification permission (Android 13+)

## Known Issues

### Universal
- Touch injection uses ADB `input` command (~50-100ms latency)
- INJECT_EVENTS permission requires system signature (not available on stock devices)
- Scroll injection is approximate (swipe-based)

### Samsung
- No known issues

### Pixel
- Not yet tested

### OnePlus
- Not yet tested

## Testing Your Device

1. Connect device via USB
2. Run `openmirror devices` to verify connection
3. Run `openmirror --diagnostics` for detailed info
4. Report issues at https://github.com/openmirror/openmirror/issues
