# OpenMirror

Open-source, end-to-end encrypted screen mirroring and control between a desktop and an Android phone. One minimal window that is just your phone screen.

- **Desktop (Host):** pure Rust UI (`eframe`/`egui` + `wgpu`)
- **Android (Companion):** Kotlin, `MediaProjection` + Accessibility
- **Link:** LAN Link over Wi-Fi (primary) or USB Link (AOA primary, ADB fallback), one E2E-encrypted Mirror Session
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

Run the unified check from the repository root (Rust and Android):

```bash
bash scripts/check.sh
```

It covers Rust formatting, clippy, workspace tests (including the protocol doc-contract test),
desktop build, terminology check, and Android debug build/unit tests; see the script for the exact
commands. `ANDROID_HOME` is used if set, otherwise `$HOME/Android/Sdk` when that directory exists.
`scripts/check.sh` uses `/var/tmp/openmirror-target` when `/var/tmp` is writable (else the repo-local
ignored `target/`) unless `CARGO_TARGET_DIR` is set. For manual `cargo` commands, export
`CARGO_TARGET_DIR=/var/tmp/openmirror-target` to share that cache.

## Decisions

See `docs/adr/` and `GLOSSARY.md`. Product surface is locked in `docs/adr/0004-v1-scope-minimal-mirror.md`.
Host video decode backends (VA-API / Media Foundation / VideoToolbox with automatic software
fallback) and their platform status are documented in `docs/decoding.md`.


## LAN Link troubleshooting

The Host listens on TCP `0.0.0.0` with a random port per run (shown in the QR payload and the
mDNS `port` TXT record). If the phone cannot connect over the LAN Link, allow that Host TCP port
through the host firewall, and allow UDP `5353` for mDNS discovery of `_openmirror._tcp.local.`.
Discovery also needs mDNS available (for example `avahi-daemon` on Linux) and the multicast route
(for `224.0.0.251`) on the LAN interface rather than a VPN. QR pairing only needs the Host TCP
listener port to be reachable from the phone; direct Companion reconnect also uses the saved Host
LAN `address` and `port`.

## Control

When a trusted phone is connected, the Mirror View sends input to the phone only over the
encrypted session. Click/tap and drag on the phone screen map proportionally to normalized device
coordinates; points in aspect-fit letterbox bars are ignored. Scroll sends a normalized swipe,
and keyboard typing goes to the phone's focused text field (best effort, see limitations).

### Floating Capsule

The compact Floating Capsule at the bottom of the Mirror View appears only while connected. It
stays hidden at rest and fades/slides in on pointer movement or hover over the Mirror View,
window focus, or a keyboard shortcut; it stays visible while hovered or while its overflow is
open, then hides again after a short idle delay.

| Button | Action |
| --- | --- |
| Home | Android Home |
| Back | Android Back |
| Recents | Android Recents |
| Lock | Lock screen (Android 9+) |
| Rotate | Rotate 90° clockwise via Android system rotation settings (requires Modify system settings special access); pauses auto-rotate during the session and restores the prior state when it ends |
| More | Toggles overflow: Notifications, Quick Settings, Volume +, Volume - |

The More -> Notifications control opens the phone's notification shade; it is separate from
transient Mirror Notification banners shown in the top-right of the Mirror View.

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

### Accessibility, rotation, and notification onboarding (Companion)

Control injection uses Android Accessibility; rotation uses the `WRITE_SETTINGS` special access.
Mirror Notification forwarding uses optional Android notification-listener access. No ADB, shell,
or root is used.

1. Install/open the Companion app. The Pairing screen shows the Pairing actions (QR scan and USB)
   with secondary sections collapsed; complete QR Pairing.
2. Expand **Permissions & setup** on the Pairing screen (or on the connected screen) and tap
   **Enable** on the **Control access** card.
3. In Android Settings > Accessibility > OpenMirror, enable the service, then return to the app.
4. The **Permissions & setup** summary and card show Control on / "Accessibility is enabled";
   expand it again on the connected screen to confirm.
5. In **Permissions & setup**, tap **Allow** on the **Rotation control** card and grant
   **Modify system settings**. Without this grant Rotate leaves the orientation unchanged and the
   Companion reports the missing access.
6. Optional Mirror Notifications: in **Permissions & setup**, tap **Allow** on the **Notification
   access** card, enable OpenMirror in Android's notification-listener access settings, and return
   to the app. The summary and card show enabled/disabled status honestly; Pairing, mirroring, and
   control still work without it. While Connected with a trusted Host, the Companion forwards only
   newly posted eligible notifications and skips its own notifications,
   ongoing/foreground-service notifications, group-summary duplicates, updates/removals, and
   existing notifications on connect. Notification content is never logged or written to disk by
   the Companion.

Honest Android limitations:

- Touch/drag use `dispatchGesture` with continued strokes; scroll is injected as a swipe gesture.
- Keyboard input is best-effort through the focused node, because Android Accessibility has no
  general key-injection API. Printable text edits the focused editable node with
  `ACTION_SET_TEXT` (replacing the current selection; only Down applies text, Up is ignored so
  text is not doubled). Enter uses the IME action when offered or inserts a newline, Backspace and
  Forward Delete edit around the selection, Tab inserts a tab, Left/Right, Up/Down (by line),
  Home/End, and Page Up/Down (by a line-page step) move the caret/selection
  (`ACTION_SET_SELECTION`, Shift extends), Ctrl+A selects all, and Ctrl+C/X/V request
  copy/cut/paste node actions (Ctrl+V sends the paste chord even when the Host clipboard is
  empty). On non-editable focused content arrows and Page Up/Down request node scrolling.
  Arbitrary keycodes, shortcuts, modifier chords, IME composition and games remain unsupported;
  some apps/password fields may reject edits or mask existing text.
- The Mirror View opens at the phone's native pixel size (1:1 mapped to desktop physical pixels
  through the OS scale factor) when it fits the available work area, otherwise it scales down
  uniformly to fit while preserving Android's aspect ratio. It can be freely resized between a
  sensible minimum and the phone's native 1:1 size (never upscaled past native); the frame is
  always aspect-fit with letterbox/pillarbox bars (never stretched or cropped), input mapping
  ignores the bars and uses the rendered phone rect, and the Floating Capsule follows the rendered
  phone rect. Rotation or stream-geometry changes clear the stale frame, require a keyframe, and
  re-fit the window.
- A Failed Companion screen can reconnect a trusted Host directly (in addition to Try again and
  Forget desktop). On the Host, each trusted phone has a Reconnect action that clears backoff,
  resumes USB/ADB attempts and shows an honest reconnecting/waiting state because the Host cannot
  dial a phone over LAN itself.
- Lock requires Android 9+; Quick Settings uses the global action on Android 12+ and a shade
  swipe fallback on older versions.
- Rotate changes Android's system rotation (`ACCELEROMETER_ROTATION` / `USER_ROTATION`) via the
  `WRITE_SETTINGS` special access; Android Accessibility has no API to force a specific app's
  orientation, so apps locked to a fixed orientation may ignore the system rotation. Rotate pauses
  auto-rotate (`ACCELEROMETER_ROTATION=0`), switches to the next quarter turn, and remembers the
  prior auto-rotate and user-rotation settings; the Companion restores them when the Mirror
  Session ends (End session, forget, disconnect/link loss, shutdown, or service teardown) and
  retries a failed restore later. Without the grant the Companion shows a status/toast and leaves
  rotation unchanged.
- Forget Trust removes the local pin/endpoint first and, over an established trusted session,
  then sends an encrypted `TrustRevoke` so the peer forgets too. If the local save fails, the pin
  and active session stay intact and the Companion/Host reports the error instead of sending a
  revoke. If the peer is offline the revoke cannot be delivered; the local Forget still completes
  and the other device must forget locally as well.

### Manual physical-device smoke check

1. Open the Companion: confirm the Pairing screen shows **Scan QR code** and **Connect with USB**
   prominently, with **Permissions & setup** and **Trusted desktops** collapsed by default. Pair
   Host and Companion over LAN; confirm SAS on both; allow screen capture on the phone.
2. Expand **Permissions & setup** on the Companion Pairing/Connected screen and confirm **Control
   access**, **Rotation control**, and **Notification access** cards are reachable with honest
   enabled/disabled status and actions. On the phone open Settings > Accessibility > OpenMirror
   and enable Control access; return and confirm the summary and card show Control on /
   Accessibility enabled. Confirm the Connected screen shows the connected state and **End
   session** prominently with secondary sections collapsed by default.
3. In the Host Mirror View tap an app icon, drag a list, scroll with the mouse wheel, and type
   into a text field; confirm the phone responds. Also verify Enter, Backspace/Delete, Tab,
   arrows, Home/End/Page keys, and Ctrl+A/C/X/V on the focused field, and that unsupported keys
   (for example F5) do nothing.
4. Tap each capsule button: Home, Back, Recents, Lock, Rotate, and More -> Notifications, Quick
   Settings, Volume +, Volume -. Repeat with the keyboard shortcuts above. For Rotate, grant
   Modify system settings first and confirm the phone rotates with auto-rotate paused; ending the
   Mirror Session (or forget/disconnect/shutdown/service teardown) restores the prior auto-rotate
   and user-rotation settings, and revoking the grant makes Rotate report the missing access and
   leave rotation unchanged.
5. Start a drag on the Host and disconnect/end the session (or stop the phone's Wi-Fi) mid-drag;
   confirm the phone is not left with a stuck touch and the Host shows Reconnecting with control
   disabled.
6. Reconnect without re-pairing; confirm control works again only after the trusted encrypted
   session is Connected.
7. On a monitor with OS scaling, confirm the Mirror View opens at the phone's native 1:1 size when
   it fits (otherwise scaled down preserving aspect), cannot resize larger than native 1:1,
   letterboxes on mismatched window shapes, ignores input in the bars, keeps the Floating Capsule
   anchored to the rendered phone rect, and re-fits cleanly on Rotate.
8. While mirroring a moving screen (video or fling a list), also throttle or briefly interrupt the
   network: confirm motion stays free of torn/smeared frames, and after loss/rotation the Host
   clears the stale frame and resumes only on the fresh keyframe requested via `VideoFeedback`.
9. Mirror Notification banners: expand **Permissions & setup** on the Companion and verify the
   **Notification access** card shows disabled until granted and links to system
   notification-listener settings; confirm Pairing, mirroring, and control still work while it is
   disabled. With access granted
   and a trusted Mirror Session Connected, post a new Android notification on the phone and
   confirm its app label/title/text appear as an encrypted Mirror Notification banner on the
   Host; confirm its update/removal, the Companion's own foreground notification, ongoing
   notifications, and group summaries are skipped, and no existing notifications appear on
   connect. Confirm banners appear stacked in the top-right of the Mirror View (at most the three
   most recent), remain clear of the Floating Capsule (the capsule hides if no clear placement
   fits), auto-dismiss after about five seconds, and can be clicked Dismiss without
   sending a touch to the phone. Confirm the existing More -> Notifications control (or Ctrl+Alt+N)
   still opens the phone's notification shade, banners are display-only with no OS-native
   notification, and notification text never appears in Host logs, Trust files, or the OS
   notification center.
10. Floating Capsule motion and states: leave the Mirror View idle and confirm the Floating
    Capsule is hidden at rest; move the pointer over the Mirror View, hover the capsule, focus the
    window, or use a shortcut and confirm it fades/slides in with distinct hover/active/pressed
    states; confirm it stays visible while hovering or while More is open and fades out after
    idle. Confirm Home, Back, Recents, Lock, Rotate, More -> Notifications/Quick Settings/Volume
    +/Volume - and every keyboard shortcut still work, including Esc closing More before acting
    as Back. Resize the window through portrait and landscape and confirm the capsule stays
    anchored to the rendered phone rect and never overlaps top-right Mirror Notification banners
    (even with several banners stacked).
11. QR presentation and scanner: on the Host Pairing card confirm the QR has a sharp module grid
    at OS scaling, a clear white four-module quiet zone, clean centered framing, and a countdown
    that warns near expiry; tap Refresh and confirm a fresh QR renders immediately, and trigger a
    pairing failure/expiry and confirm the error state and Try again recover without pinning
    Trust. On the Companion tap **Scan QR code** and confirm the dimmed viewfinder sits clear of
    the guidance panel with white corner brackets and alignment guidance, Cancel returns to
    Pairing, and scanning succeeds at several distances, angles, and lighting/glare conditions;
    deny camera permission and confirm Camera unavailable with Retry/Back. Camera scan
    reliability and visual clarity are verified manually, not in CI.

### Latency and hardware verification (measured status)

No physical Android phone, USB Link, or LAN Link has been available with this work, so
glass-to-glass latency on hardware is **not measured**. Neither target is claimed as met or
missed; both remain unverified until the manual procedure below is run on real devices.

| Link | Target (glass-to-glass) | Measured on physical hardware | Status |
| --- | --- | --- | --- |
| USB Link (AOA/ADB) | 30–50 ms | Not measured | Unverified; target not claimed met |
| LAN Link | 60–120 ms | Not measured | Unverified; target not claimed met |

Hardware H.264 status:

- Android Companion hardware MediaCodec encoder: compiled and JVM-tested only; not run on a phone
  here (uses CBR when the encoder advertises support, realtime priority 0, and requests a sync
  frame on encoder start/reconfigure).
- Host Linux VA-API decoder: probe and fallback are tested on this development host (AMD Ryzen 5
  3550H, Fedora Linux 45); its radeonsi driver exposes no H.264 decode profile, so the Host probes
  VA-API, logs the reason, and selects the `rusty_h264` fallback. Actual VA-API H.264 decode was
  not verified here.
- Host Windows Media Foundation and macOS VideoToolbox decoders: cross-target type-checked only;
  not run on Windows or macOS hardware.

Measured Host software fallback cost (release build on the same AMD Ryzen 5 3550H laptop, 30
frames of 720x1600 H.264, median of 5 runs): **8.55 ms/frame** software decode + YUV→RGBA
conversion (raw `rusty_h264` decode 3.36 ms/frame; YUV→RGBA conversion 3.91 ms/frame). This covers
only one Host-side stage, not Android capture/encoding, the Link, Host UI texture upload, or display
scan-out, so it is not glass-to-glass latency. Reproduce with:

```bash
CARGO_TARGET_DIR=/var/tmp/openmirror-target cargo test --release -p openmirror-desktop \
  software_decode_and_convert_cost_measurement -- --ignored --nocapture
```

Pacing/bitrate work stayed inside the existing protocol (no wire-format change): ordered decode
with one retained frame and no extra queue on the Host, a single pending slot per frame/waiting
keyframe on the Companion, realtime encoder priority and CBR when advertised, and the existing
`VideoFeedback` AIMD bounds (400 kbps–6 Mbps). Software YUV→RGBA conversion now shares each chroma
sample across its 2x2 luma block and recycles decoded YUV planes in `rusty_h264`.

Glass-to-glass measurement procedure (requires a physical phone and Host display):

1. Build the release Host (`cargo build --release -p openmirror-desktop`) and debug APK, pair, and
   connect over the Link under test (USB Link or LAN Link). Confirm the Host stderr line reports
   either the hardware decoder selected or `software (rusty_h264)` with the fallback reason.
2. Display a millisecond clock/stopwatch or moving timestamp on the phone, and record the physical
   phone screen and the Host Mirror View together with a second camera at 120–240 fps.
3. For at least 10 timestamp changes per Link, count camera frames between the change on the
   physical phone screen and the same change on the Host display. Latency is
   `frames / camera_fps * 1000 ms`; record median and range, plus Host/phone hardware, resolution,
   frame rate, and selected decoder.
4. Publish the measured numbers per Link in this section; report any target missed rather than
   omitting or rounding it toward the target.
