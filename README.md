# OpenMirror

Open-source, end-to-end encrypted screen mirroring and control between a desktop and an Android phone. One minimal window that is just your phone screen.

- **Desktop (Host):** pure Rust UI (`eframe`/`egui` + `wgpu`)
- **Android (Companion):** Kotlin, `MediaProjection` + Accessibility
- **Transport:** Wi-Fi (primary) or USB (AOA primary, ADB fallback), one E2E-encrypted framed stream
- **Pairing:** QR over LAN or USB plug-in, 6-digit SAS confirmation, auto-reconnect without an account
- **License:** Apache-2.0, no cloud, no telemetry, no paid tier

## Status

Early v1: E2E encrypted pairing/trust, H.264 screen mirroring, and control input (touch, drag,
scroll, keyboard, navigation, volume, rotate) are wired end-to-end. iOS is deferred.

## Structure

```
crates/core      E2E crypto primitives + v1 wire framing
crates/desktop   Pure Rust Host window
android          Kotlin Companion app skeleton
docs/adr         Architecture decisions
GLOSSARY.md      Domain vocabulary
```

## Build and test

```bash
cargo test -p openmirror-core
cargo check -p openmirror-desktop
```

## Decisions

See `docs/adr/` and `GLOSSARY.md`. Product surface is locked in `docs/adr/0004-v1-scope-minimal-mirror.md`.
Host video decode backends (VA-API / Media Foundation / VideoToolbox with automatic software
fallback) and their platform status are documented in `docs/decoding.md`.


## Control

When a trusted phone is connected, the Mirror View sends input to the phone only over the
encrypted session. Click/tap and drag on the phone screen map proportionally to normalized device
coordinates; points in aspect-fit letterbox bars are ignored. Scroll sends a normalized swipe,
and keyboard typing goes to the phone's focused text field (best effort, see limitations).

### Floating Capsule

The compact capsule at the bottom of the Mirror View appears only while connected:

| Button | Action |
| --- | --- |
| Home | Android Home |
| Back | Android Back |
| Recents | Android Recents |
| Lock | Lock screen (Android 9+) |
| Rotate | Best-effort rotate (Android Accessibility cannot force app rotation) |
| More | Toggles overflow: Notifications, Quick Settings, Volume +, Volume - |

### Keyboard shortcuts

Shortcuts use **Ctrl+Alt** (Cmd+Option on macOS) so normal typing is not intercepted; plain
**Esc** also maps to Back.

| Shortcut | Action |
| --- | --- |
| Ctrl+Alt+H | Home |
| Ctrl+Alt+B | Back |
| Ctrl+Alt+R | Recents |
| Ctrl+Alt+L | Lock |
| Ctrl+Alt+O | Rotate |
| Ctrl+Alt+M | Toggle More overflow |
| Ctrl+Alt+N | Notifications |
| Ctrl+Alt+Q | Quick Settings |
| Ctrl+Alt+Up / Ctrl+Alt+Down | Volume up / down |
| Esc | Back |

### Accessibility onboarding (Companion)

Control injection uses Android Accessibility; no ADB, shell, or root is used.

1. Install/open the Companion app and complete QR Pairing.
2. On the Pairing screen tap **Enable** on the **Control access** card (or on the connected screen
   tap **Enable Accessibility** if the warning is shown).
3. In Android Settings > Accessibility > OpenMirror, enable the service, then return to the app.
4. The Pairing card should read "Accessibility is enabled"; the connected screen shows
   "Control ready" instead of the warning.

Honest Android limitations:

- Touch/drag use `dispatchGesture` with continued strokes; scroll is injected as a swipe gesture.
- Keyboard input uses the focused editable node's `ACTION_SET_TEXT` (append/backspace/newline);
  arbitrary hardware key synthesis is not available through Accessibility, and some apps/password
  fields may not accept text or may mask existing text.
- Lock requires Android 9+; Quick Settings uses the global action on Android 12+ and a shade
  swipe fallback on older versions.
- Rotate has no Accessibility API to force another app's orientation; the device's auto-rotate
  setting governs rotation.

### Manual physical-device smoke check

1. Pair Host and Companion over LAN; confirm SAS on both; allow screen capture on the phone.
2. On the phone open Settings > Accessibility > OpenMirror and enable Control access. Confirm the
   Companion card/connected screen shows Accessibility enabled.
3. In the Host Mirror View tap an app icon, drag a list, scroll with the mouse wheel, and type
   into a text field; confirm the phone responds.
4. Tap each capsule button: Home, Back, Recents, Lock, Rotate, and More -> Notifications, Quick
   Settings, Volume +, Volume -. Repeat with the keyboard shortcuts above.
5. Start a drag on the Host and disconnect/end the session (or stop the phone's Wi-Fi) mid-drag;
   confirm the phone is not left with a stuck touch and the Host shows Reconnecting with control
   disabled.
6. Reconnect without re-pairing; confirm control works again only after the trusted encrypted
   session is Connected.
