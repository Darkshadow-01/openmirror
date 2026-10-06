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
- Mirror-view control is injected on-device via `InputManager.injectInputEvent()`; the CLI (`openmirror input`) still runs the on-device `input` command over ADB (~50-100ms latency)
- Input injection requires `INJECT_EVENTS`; failed injections are dropped; logged when the injector is unavailable or throws (logcat tag `OpenMirrorInput`)
- Scroll is an `ACTION_SCROLL` axis event injected at the device's last touch position

### Samsung
- No known issues

### Pixel
- Not yet tested

### OnePlus
- Not yet tested

## Mirror View Display Notes (D7 validation)

- **DPR (Chromium/Linux verified):** 100 / 125 / 150 / 200% — canvas backing matches CSS×DPR exactly, no canvas↔bezel seams; touch payloads are CSS-based (DPR-independent).
- **Rounded-corner hit-testing:** the frame's `border-radius` clips pointer events at the outermost corner pixels (they are not device screen) — taps land ~16px inset from a corner; exact-corner math is covered by Rust unit tests (`test_map_touch_corners_and_center`).
- **Toolbar overlap:** the auto-hide session toolbar spans the frame's top ~32px while visible; taps there reach the toolbar until it hides (3s inactivity).
- **Not yet verified:** macOS/Windows display paths (CI builds and unit-tests all 3 OSes via `.github/workflows/build.yml`, but no GUI/display automation runs off Linux) and physical-device input (`getevent`) — manual evidence gaps.

## Testing Your Device

1. Connect device via USB
2. Run `openmirror devices` to verify connection
3. Run `openmirror --diagnostics` for detailed info
4. Report issues at https://github.com/openmirror/openmirror/issues
