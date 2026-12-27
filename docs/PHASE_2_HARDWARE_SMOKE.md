# Phase 2 Hardware Smoke Checklist

Status: **49/50 rows below are PENDING hardware runs; A2 is GREEN** (2026-12-26
physical OnePlus IV2201 Android 13 run). Rows not covered by that run cannot be
verified on the build host (no second OS host, no live LAN across machines, no
OS keychain/portal confirmation dialogs). This checklist is the written per-OS /
per-device smoke plan required by Phase 2g (#69); check items off with the
host/device/date/evidence noted in the PR or release runbook. Authoritative
per-row status, host-only/loopback evidence executed on 2026-12-24, and the
2026-12-26 physical-device details are recorded in
[PHASE_2_HARDWARE_SMOKE_RESULTS.md](PHASE_2_HARDWARE_SMOKE_RESULTS.md).

## What is already automated (no hardware substitute claimed)

| Area | Automated coverage | Hardware still required for |
|---|---|---|
| Loopback QUIC fake device | `crates/core/tests/quic_transport.rs`, `crates/core/tests/handoff.rs`, `crates/core/tests/fault_injection.rs` (UDP relay packet loss, abrupt close/unplug, hostile/oversized frames, bad file hash, resume ordering) | Real Wi-Fi loss, mDNS across hosts, Android `kwik` ↔ desktop `quinn` interoperability |
| Desktop LAN runtime | `crates/desktop/src/commands/continuity/tests.rs` unit tests (loopback QUIC clipboard/notification/quick-reply/file send+receive, encrypted LAN video to a render sink at true aspect ratio, malformed/misrouted/oversized video rejection, capability gating, duplicate clipboard/echo guard, tampered hash cleanup, oversized header/chunk rejection, first-pairing SAS lock, saved pinned endpoint reconnect, USB unplug fallback, failed USB promotion returning to live LAN, successful promotion rekey, idle on LAN loss, authorized Touch/Key/Scroll/raw-keycode/DeviceControl/Rotate/InputMode/RelativeMouse sends with unverified/stopped/missing-session rejection, and #101 prefs validation/migration, sealed USB video capabilities/identity decrypt, and fail-closed settings negotiation) | OS keychain pins, real pairing SAS UI, actual OS clipboard/notification permissions, real Android↔desktop LAN H.264 decode/render, real USB replug/promotion, real power/volume/stay-awake behavior, live physical-device rotation and resize, real `/dev/uhid` HID input, live USB/LAN per-device video settings apply |
| Frontend system flows | `crates/desktop/tests/flows/wireless-debugging.spec.ts` (Android 11+ wireless pairing form → normal session path, inline pairing error with no deploy/session, invalid-port rejection), `lan-pairing.spec.ts` (desktop LAN discovery/saved endpoint pairing, SAS lock until verify, reject by identity, no USB `start_raw_session` call, and LAN frame render through the session view), `continuity-flows.spec.ts`, `lan-continuity.spec.ts` (including truthful `transport:handoff` UI transport badge and drawer states), `mirror-view.spec.ts` (Rotate/layout/touch), `u2-controls.spec.ts` (device-control menu rows, stay-awake toggle, capability-off honest-disable, forced-click drop, UHID mode toggle/relative mouse/disable), `paired-devices.spec.ts` (#101 capability disabled states/limits and prefs persistence), and `real-backend.spec.ts` (real desktop backend via feature-gated `openmirror-test-bridge`: SQLite settings, #101 real SQLite video prefs persistence/rejection, loopback QUIC device events, clipboard, quick reply, drag-drop file, unplug failure) | Real Tauri window/WebView, native Notification permission, OS clipboard focus rules, real USB promotion prompt, real device capability reports in the settings dialog, live wireless-debugging pairing/deploy over real Wi-Fi/`adb`, physical LAN pairing/SAS/keychain and real LAN video decode/render |
| Wireless ADB bootstrap | `crates/core/src/transport/adb.rs` `wireless_fake_adb` unit tests (fake `adb` success, wrong/expired code, unreachable device/pairing dialog, connect failure + endpoint cleanup, missing/outdated `adb`, invalid host/ports/code, flag-injection guard, already connected, whitespace trim) | Real Android 11+ phone, real `adb pair`/`adb connect` over same-LAN Wi-Fi, screen-capture consent and encrypted session end-to-end |
| Android JVM | `android-server/server-apk/src/test/java/com/openmirror/server/` (`DesktopTrustTest`, `PermissionDeniedContractTest`, `FileTransferTest`, `HandoffTest`, `ClipboardEchoGuardTest`, `InjectorProtocolTest`, `UhidInputTest`, `KeyInjectionTest`, `LanControlDispatchTest`, `VideoEncodingTest`, `VideoCapabilitiesWireTest` including #101 settings-vs-advertised-support cases, `RotationContractTest`, `LanVideoTest`, `LanVideoContractTest`, …; #101 Gradle run pending on build host) | Android runtime permissions, MediaProjection consent, notification listener access, real capture/Opus/notification relay, real focused-app carriage of modifier chords/repeat/Unicode text, real MediaCodec H.264/H.265 probe, live bitrate/FPS/resolution apply and hardware fallback, #101 live USB/LAN video settings apply, OEM/API support for screen-off, stay-awake, power and volume controls, live physical display rotation and encoder reconfigure |
| Desktop device-control paths | `send_device_control` SAS/unverified/unknown-action/missing-session tests in `commands/input.rs`; Playwright `u2-controls.spec.ts` covers device-control menu rows, stay-awake toggle, capability-off honest-disable and forced-click drop; CLI parser/JSON/completion tests cover `input device` | Real device/OEM behavior, user-visible power/volume key effects, and unsupported-path reporting/log evidence on hardware |
| Optional physical HID mode (UHID) | `InjectorProtocolTest` (InputMode/RelativeMouse IPC + wire bounds), `UhidInputTest` (no device before enable, rollback when `/dev/uhid` missing, keyboard/relative-mouse reports, HID keymap coverage, destroy lifecycle), `LanControlDispatchTest`, `android_wire_contract` variant 9/10 checks, `commands/input.rs` `send_input_mode`/`send_relative_mouse` SAS/range tests, and Playwright `u2-controls.spec.ts` mode toggle/relative mouse/disable checks | Real `/dev/uhid` kernel permission, physical HID enumeration, game/app acceptance, OEM availability, and honest fallback/log evidence on hardware |

Reproduce automated suites locally:

```bash
# Runs all runnable checks below, prints host/adb details, and writes
# target/hardware-smoke-evidence.log; exits non-zero if a runnable step fails.
scripts/hardware-smoke-evidence.sh
```

Or run steps individually:

```bash
cargo fmt --check
CARGO_BUILD_JOBS=2 cargo clippy --workspace --all-targets -- -D warnings
CARGO_BUILD_JOBS=2 cargo test --workspace
cd android-server && ./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest
cd crates/desktop && npm ci && npm run lint && npm run build
cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge
cd crates/desktop && OPENMIRROR_REQUIRE_REAL_BACKEND=1 npx playwright test
cd crates/desktop && npx playwright test
cargo bench -p openmirror-core --bench latency
cargo bench -p openmirror-desktop --bench latency
```

Build `crates/desktop/dist` before checking/testing the desktop crate on a clean
checkout (`tauri::generate_context!` embeds it). The real-backend Playwright spec
fails instead of skipping when `OPENMIRROR_REQUIRE_REAL_BACKEND=1` and the bridge
binary is missing; the desktop `ffmpeg` feature tests need distro FFmpeg dev libs
(or `FFMPEG_DIR`) with an H.264 decoder and are skipped on hosts without them.

## Preconditions for every hardware run

- [ ] Desktop and Android are on the same LAN; router/AP does not isolate clients
      (or record the exact AP/client-isolation limitation and test over a hotspot).
- [ ] Build desktop from the ticket branch (`cargo build -p openmirror-desktop`)
      and sideload the matching `server-apk` debug APK.
- [ ] On Android 13+, notification permission state is recorded (granted/denied)
      before testing the Trust notification and mirroring.
- [ ] OS keychain/pin store is empty for first-pairing rows, then cleared between
      device-reset rows (`lan-peer-<fp>` entries removed / app data cleared).

## Per-OS host matrix

Record host OS, version, display server (X11 / Wayland / macOS / Windows), and
result (PASS / FAIL / BLOCKED + notes/screenshots/logs).

### Linux — Wayland (KDE Plasma) and X11

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| L1 | Launch + real Tauri IPC | Start desktop; open Settings → Continuity | Real SQLite-backed switches hydrate; no console IPC errors | PENDING hardware |
| L2 | mDNS discovery | Paired Android advertising on LAN; open Connect popover | Device appears with label/platform within browse timeout (record if VPN interface is picked) | PENDING hardware |
| L3 | First pairing SAS + keychain | Pair fresh phone | 6-word SAS shown; data sends locked until Verify; key persisted in Secret Service/KWallet | PENDING hardware |
| L4 | Reject / changed key | Reject SAS once; then reconnect same key; then change peer key | Reject pins nothing; reconnect is silent; changed key fails closed | PENDING hardware |
| L5 | Clipboard both ways | Enable Clipboard sync, resume; copy on each side, repeat same text, pause/resume | Text crosses over encrypted QUIC; duplicates/echoes do not loop; pause blocks both directions; OS clipboard write permission behaviour recorded | PENDING hardware |
| L6 | Notifications + quick reply | Enable notification access on Android + desktop alerts; post notification; reply | Mirrored entry appears RAM-only; OS toast appears if permitted; quick reply reaches Android app | PENDING hardware |
| L7 | File transfer both ways | Drag-drop a multi-chunk (>256 KiB) file desktop→phone; send phone→desktop; cancel one mid-flight | Progress/completion events render; SHA-256 verified final file; `.part` removed on cancel/tamper; file bytes correct | PENDING hardware |
| L8 | Unplug / reconnect during mirror | Start LAN session (and USB if available); unplug USB while mirroring; replug USB to attempt promotion (including a failed promotion path); then drop Wi-Fi | Fallback/`promoting_usb`/`usb_active`/idle events reach UI promptly (not 30 s idle timeout); failed promotion stays on LAN; successful promotion rekeys; resend fails honestly after LAN loss | PENDING hardware |
| L9 | Lossy Wi-Fi | Throttle/lossy AP (or Wi-Fi distance) during clipboard/file | Transfer still completes/reports failure honestly; no duplicate clipboard loop | PENDING hardware |
| L10 | Permission denied | Deny desktop Notification permission and clipboard read/write | UI reports blocked/error; RAM-only history retained; no crash | PENDING hardware |
| L11 | Per-device video settings UI + persistence (#101) | Pair an Android device; open Settings → Devices → Edit video settings; verify the global default codec row is gone; with a device that reports only H.264, check H.265 is disabled with a reason; save valid prefs, restart desktop, reopen the dialog; also try an out-of-capability value | Dialog reflects reported capabilities; unsupported codecs are honestly disabled with reasons; valid values persist from SQLite `paired_devices` across restart; invalid/incompatible values are rejected inline without persisting | PENDING hardware |
| L12 | Live USB + LAN video settings apply/clamp (#101) | With an active USB session, change prefs (bitrate/FPS/size and H.265 where supported); repeat over LAN after SAS; reconnect trusted and observe persisted prefs; attempt a settings change on a locked/unsupported session | Desktop sends clamped prefs on connect and live edits to the matching active leg only; bitrate applies live and codec/resize/FPS restart as supported; unsupported/rejected/locked updates fail closed with the encoder unchanged; no USB/LAN encoder cross-wiring | PENDING hardware |

### macOS

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| M1 | Launch + local network permission | Start desktop, discover/pair | macOS local-network prompt handled; discovery and pairing succeed | PENDING hardware |
| M2 | Keychain pins | First-pair Verify, relaunch, reconnect | Keychain pin persists; reconnect silent; reject pins nothing | PENDING hardware |
| M3 | Clipboard + notifications | Same as L5/L6 | Clipboard crosses; OS notification permission prompt/toast and quick reply work | PENDING hardware |
| M4 | File transfer | Same as L7 | Multi-chunk transfer complete, cancel cleanup, correct bytes | PENDING hardware |
| M5 | Unplug / LAN drop | Same as L8 | Prompt fallback/idle event; sends fail honestly | PENDING hardware |
| M6 | Per-device video settings UI + live USB/LAN apply (#101) | Same as L11/L12 | Same expected results | PENDING hardware |

### Windows

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| W1 | Launch + firewall prompt | Start desktop, pair over LAN | Firewall allowance handled; discovery/pairing/QUIC succeeds | PENDING hardware |
| W2 | Credential Manager pins | First-pair Verify, relaunch, reconnect | Pin persists; silent reconnect; reject pins nothing | PENDING hardware |
| W3 | Clipboard + notifications + quick reply | Same as L5/L6 | Clipboard crosses; Windows toast/quick reply (if supported) works or fails honestly | PENDING hardware |
| W4 | File transfer | Same as L7 | Multi-chunk complete, cancel cleanup, correct bytes | PENDING hardware |
| W5 | Unplug / LAN drop | Same as L8 | Prompt fallback/idle event; sends fail honestly | PENDING hardware |
| W6 | Per-device video settings UI + live USB/LAN apply (#101) | Same as L11/L12 | Same expected results | PENDING hardware |

## Per-device matrix

Run the host rows above with each available device; record Android version,
OEM, and whether the device is stock/unrooted.

### Android 13+ (stock, runtime notification permission)

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| A1 | Permission denial paths | Deny POST_NOTIFICATIONS; deny RECORD_AUDIO; deny MediaProjection consent | Notification/audio denial still allows screen mirroring; projection denial finishes without starting mirroring | PENDING hardware |
| A2 | Trust notification / first pairing | First LAN pairing from phone; accept desktop key | Android Trust notification/confirmation matches desktop SAS; data locked until accepted | GREEN (2026-12-26; see RESULTS) |
| A3 | Clipboard echo guard | Copy same text desktop↔phone repeatedly | No ping-pong loop; only one entry per distinct text | PENDING hardware |
| A4 | Notification listener + quick reply | Grant notification access; send message; reply from desktop | Notification appears; quick reply delivered to messaging app | PENDING hardware |
| A5 | File transfer receive/send | Send >256 KiB file both ways | Phone writes verified file; desktop receives verified file; cancel leaves no `.part` | PENDING hardware |
| A6 | LAN audio (Phase 3) | Observe audio state with capture allowed/denied and on API <29 | Runtime reports audio availability honestly (enabled only when capture/Opus is supported and permitted; disabled with a reason otherwise); ABR feedback reaches the dedicated LAN encoder | PENDING hardware |
| A7 | Reconnect / unplug | Drop Wi-Fi, restore; unplug USB during mirror | Runtime reports loss/fallback promptly; no stalled ghost session | PENDING hardware |
| A8 | Keyboard, modifiers, repeat, Unicode | Focus a text field; type shifted/ctrl chords, hold a key for repeat, send non-ASCII/Unicode text (e.g. `héllo 🚀`) and IME composition over USB and LAN control; press Ctrl+W/F11 and alt-tab/refocus while holding a key | Modifier chords and repeat reach the focused app; Unicode text inserts correctly; desktop shortcuts never reach the device; held keys release on focus loss; no text content appears in helper logs | PENDING hardware |
| A9 | Trusted device controls | In the desktop session menu, send Turn screen off, toggle Keep device awake / Allow device to sleep, then Power, Volume up, and Volume down; repeat over USB and LAN control | Screen power follows where the OEM/API supports it and mirroring remains controllable; stay-awake toggle changes device sleep behavior; power/volume keys take effect; unsupported OEM/API paths log and no-op without crashing or claiming success in the UI; no payload/content logging; verify controls are denied before SAS verification | PENDING hardware |
| A10 | Video codec/quality settings | Query reported video capabilities; request H.264 720p/30 fps/4 Mbps, then H.265 where hardware supports it, then lower bitrate live and a FPS/resolution change | Capabilities match hardware (H.265 only if hardware exists); frames report actual codec; live bitrate changes apply without restart; resolution/FPS changes restart and resize; unsupported settings fall back honestly or are rejected unchanged | PENDING hardware |
| A11 | USB audio parity | Play audio on Android 11+ with RECORD_AUDIO granted; toggle mute/volume/output device; then deny RECORD_AUDIO or use API <29 | Audio plays over USB with existing controls; denied/unsupported session shows audio honestly disabled (not silent) | PENDING hardware |
| A12 | Wireless ADB first setup | Same Wi-Fi; enable Wireless debugging → Pair device with pairing code; enter IP, pairing port, 6-digit code, connect port in Connect popover → Pair & connect; grant capture; verify SAS; exercise input | Phone pairs/connects without USB, server APK deploys/launches, encrypted session mirrors/controls; wrong code/unreachable port show actionable errors with no session/trust left behind | PENDING hardware |
| A13 | Optional physical HID (UHID) | In an authorized trusted USB and LAN session, toggle session menu "Use physical HID input"; focus a text field/game, type chords/modifiers, move/click the mouse; toggle back to injected; disconnect and check `/dev/input`/helper log; repeat on a kernel/OEM without `/dev/uhid` | HID keyboard + relative mouse work where `/dev/uhid` permits; no HID device exists before trusted enable; disable/disconnect destroys both devices; absent `/dev/uhid` or creation failure logs honestly and falls back to injected input; Unicode text/touch/scroll/device controls still work; no HID report/token/session-key content in logs | PENDING hardware |
| A14 | USB per-device video settings (#101) | Pair desktop over USB; complete SAS; edit prefs for the device in Settings → Devices while mirroring; reconnect with saved prefs; also attempt an unsupported or unauthorized setting | Device sends sealed `VideoCapabilities` + 16-hex identity; desktop maps prefs to the paired row; clamped prefs apply on reconnect and live edits change the USB encoder only (bitrate live, codec/resize/FPS as supported); unsupported/unauthorized/malformed settings fail closed unchanged; H.265 disabled honestly when hardware lacks it | PENDING hardware |
| A15 | LAN per-device video settings (#101) | Pair over LAN; verify capabilities event; edit prefs while mirroring; reconnect trusted; attempt an edit before SAS unlock | Stream-0 `0x13`/`0x14` exchange works; persisted prefs clamp/apply after unlock/SAS; live edits apply only on the matching LAN leg; locked/unsupported/malformed settings fail closed unchanged | PENDING hardware |

### Android 11–12 (pre-13 notification permission)

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| P1 | Permission flow | Start capture without POST_NOTIFICATIONS prompt | Screen mirroring starts; audio/projection denial paths as A1 | PENDING hardware |
| P2 | Trust receiver | First LAN pairing | Trust notification/receiver path works on pre-33 | PENDING hardware |
| P3 | Clipboard/notifications/files | Same as A3–A5 | Same expected results | PENDING hardware |
| P4 | Keyboard/modifiers/Unicode | Same as A8 | Same expected results | PENDING hardware |
| P5 | Trusted device controls | Same as A9 | Same expected results; record OEM/API support for screen-off and `svc power stayon` | PENDING hardware |
| P6 | Video codec/quality settings | Same as A10 | Same expected results | PENDING hardware |
| P7 | USB audio parity | Same as A11 | Same expected results | PENDING hardware |
| P8 | Wireless ADB first setup | Same as A12 on Android 11–12 | Same expected results | PENDING hardware |
| P9 | Optional physical HID (UHID) | Same as A13 | Same expected results; record OEM `/dev/uhid` availability | PENDING hardware |
| P10 | USB + LAN per-device video settings (#101) | Same as A14/A15 | Same expected results | PENDING hardware |

### iOS

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| I1 | Scope honesty | Open desktop with iOS peer context | iOS remains Year-2 read-only skeleton; iOS LAN pairing/capture not claimed by this build; trusted device controls are honest-disabled as "iPhone mirroring is view-only" with forced clicks dropped | PENDING hardware (out of Phase 2 scope) |

## Known hardware-only gaps to close after this run

- Real cross-language QUIC handshake/ciphers (`quinn` desktop ↔ `kwik` Android),
  including AAD framing and `0x10` handoff ack on real LAN.
- Live mDNS across hosts/interfaces (build host browse selected a VPN interface).
- OS keychain/pin store writes and deletion on each desktop OS.
- OS-level clipboard/notification permission and focus behaviour in the real
  WebView (the real-backend Playwright flow uses browser clipboard/Notification
  stubs for those two APIs).
- Android runtime permissions (POST_NOTIFICATIONS, RECORD_AUDIO, MediaProjection,
  notification-listener access) and real Opus capture/playback.
- Real Android MediaCodec H.264/H.265 probe, hardware vs software fallback,
  live bitrate apply, and resolution/FPS restart/resize behaviour, plus #101
  per-device video settings persistence/disabled states and live USB/LAN apply
  against real probes.
- Wi-Fi drop/unplug timing on physical hardware and large-file transfer on real
  flash storage/network.
- Physical Android screen-off/stay-awake/power/volume behavior across OEMs and
  API levels (helper logs/no-ops unsupported paths; desktop cannot detect
  per-OEM support without a protocol response).
- Physical `/dev/uhid` availability, HID keyboard/relative-mouse enumeration
  and game/app acceptance across OEM kernels; the helper logs honest fallback
  when UHID is unavailable and the desktop has no helper status reply channel.
