# Android Companion app with MediaProjection and Accessibility

Android is a Kotlin Companion app using `MediaProjection` for screen capture and Android Accessibility for touch/key control, distributed as a direct APK/F-Droid (not Google Play in v1). The previous ADB-deployed server APK + shell-UID injector is removed. LAN Link is the primary path: QR Pairing, automatic reconnect via mDNS/last endpoint; USB Link uses AOA by default with ADB as fallback (there is no Bluetooth video path and no BLE in v1). Android requires a per-session capture consent tap and shows a foreground notification while mirroring; that is accepted as the maximum automation allowed.

## Considered Options

- ADB-only USB (scrcpy model): battle-tested, but needs developer options; kept only as fallback.
- Bluetooth transport: ruled out — throughput is far below what video needs; Apple's iPhone Mirroring uses Bluetooth only for proximity/auth and Wi-Fi for video.

## Consequences

Accessibility-based control is OEM-sensitive and direct distribution is required; ADB fallback covers blocked AOA devices.
