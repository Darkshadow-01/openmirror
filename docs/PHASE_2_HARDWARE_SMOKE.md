# Phase 2 Hardware Smoke Checklist

Status: **all rows below are PENDING hardware runs.** They cannot be verified on
the build host (no physical Android device, no second OS host, no live LAN across
machines, no OS keychain/portal confirmation dialogs). This checklist is the
written per-OS / per-device smoke plan required by Phase 2g (#69); check items
off with the host/device/date/evidence noted in the PR or release runbook.

## What is already automated (no hardware substitute claimed)

| Area | Automated coverage | Hardware still required for |
|---|---|---|
| Loopback QUIC fake device | `crates/core/tests/quic_transport.rs`, `crates/core/tests/handoff.rs`, `crates/core/tests/fault_injection.rs` (UDP relay packet loss, abrupt close/unplug, hostile/oversized frames, bad file hash, resume ordering) | Real Wi-Fi loss, mDNS across hosts, Android `kwik` ↔ desktop `quinn` interoperability |
| Desktop LAN runtime | `crates/desktop/src/commands/continuity/tests.rs` unit tests (loopback QUIC clipboard/notification/quick-reply/file send+receive, encrypted LAN video to a render sink at true aspect ratio, malformed/misrouted/oversized video rejection, capability gating, duplicate clipboard/echo guard, tampered hash cleanup, oversized header/chunk rejection, first-pairing SAS lock, unplug fallback + idle event); #101 core/desktop unit coverage for prefs validation/migration, USB sealed video capabilities/identity decrypt, and fail-closed settings negotiation | OS keychain pins, real pairing SAS UI, actual OS clipboard/notification permissions, real Android↔desktop LAN H.264 decode/render, live USB/LAN per-device video settings apply |
| Frontend system flows | `crates/desktop/tests/flows/continuity-flows.spec.ts`, `lan-continuity.spec.ts`, `paired-devices.spec.ts` (#101 capability disabled states/limits and prefs persistence), and `real-backend.spec.ts` (real desktop backend via feature-gated `openmirror-test-bridge`: SQLite settings, #101 real SQLite video prefs persistence/rejection, loopback QUIC device events, clipboard, quick reply, drag-drop file, unplug failure) | Real Tauri window/WebView, native Notification permission, OS clipboard focus rules, real device capability reports in the settings dialog |
| Android JVM | `android-server/server-apk/src/test/java/com/openmirror/server/` (`DesktopTrustTest`, `PermissionDeniedContractTest`, `FileTransferTest`, `HandoffTest`, `ClipboardEchoGuardTest`, `InjectorProtocolTest`, `KeyInjectionTest`, `LanControlDispatchTest`, `VideoEncodingTest`, `VideoCapabilitiesWireTest` including #101 settings-vs-advertised-support cases, …; #101 Gradle run pending on build host) | Android runtime permissions, MediaProjection consent, notification listener access, real capture/Opus/notification relay, real focused-app carriage of modifier chords/repeat/Unicode text, real MediaCodec H.264/H.265 probe, live bitrate/FPS/resolution apply and hardware fallback, #101 live USB/LAN video settings apply |

Reproduce automated suites locally:

```bash
cargo fmt --check
CARGO_BUILD_JOBS=2 cargo clippy --workspace --all-targets -- -D warnings
CARGO_BUILD_JOBS=2 cargo test --workspace
cd android-server && ./gradlew :server-apk:testDebugUnitTest
cd crates/desktop && npm ci && npm run lint && npm run build
cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge
cd crates/desktop && npx playwright test
```

(The real-backend Playwright spec skips locally when the bridge binary is not
built; CI's dedicated `real-backend` job builds it and sets
`OPENMIRROR_REQUIRE_REAL_BACKEND=1` so a missing bridge fails instead of skipping.)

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
| L8 | Unplug during mirror | Start LAN session (and USB if available); unplug USB while mirroring; then drop Wi-Fi | Fallback/unplug event reaches UI promptly (not 30 s idle timeout); resend fails honestly after LAN loss | PENDING hardware |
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
| A2 | Trust notification / first pairing | First LAN pairing from phone; accept desktop key | Android Trust notification/confirmation matches desktop SAS; data locked until accepted | PENDING hardware |
| A3 | Clipboard echo guard | Copy same text desktop↔phone repeatedly | No ping-pong loop; only one entry per distinct text | PENDING hardware |
| A4 | Notification listener + quick reply | Grant notification access; send message; reply from desktop | Notification appears; quick reply delivered to messaging app | PENDING hardware |
| A5 | File transfer receive/send | Send >256 KiB file both ways | Phone writes verified file; desktop receives verified file; cancel leaves no `.part` | PENDING hardware |
| A6 | LAN audio (Phase 3 gate) | Observe audio state | Audio forwarding remains honestly disabled in this build | PENDING hardware |
| A7 | Reconnect / unplug | Drop Wi-Fi, restore; unplug USB during mirror | Runtime reports loss/fallback promptly; no stalled ghost session | PENDING hardware |
| A8 | Keyboard, modifiers, repeat, Unicode | Focus a text field; type shifted/ctrl chords, hold a key for repeat, then send non-ASCII/Unicode text (e.g. `héllo 🚀`) over USB and LAN control | Modifier chords and repeat reach the focused app; Unicode text inserts correctly; no text content appears in helper logs | PENDING hardware |
| A9 | Video codec/quality settings | Query reported video capabilities; request H.264 720p/30 fps/4 Mbps, then H.265 where hardware supports it, then lower bitrate live and a FPS/resolution change | Capabilities match hardware (H.265 only if hardware exists); frames report actual codec; live bitrate changes apply without restart; resolution/FPS changes restart and resize; unsupported settings fall back honestly or are rejected unchanged | PENDING hardware |
| A10 | USB audio parity | Play audio on Android 11+ with RECORD_AUDIO granted; toggle mute/volume/output device; then deny RECORD_AUDIO or use API <29 | Audio plays over USB with existing controls; denied/unsupported session shows audio honestly disabled (not silent) | PENDING hardware |
| A11 | USB per-device video settings (#101) | Pair desktop over USB; complete SAS; edit prefs for the device in Settings → Devices while mirroring; reconnect with saved prefs; also attempt an unsupported or unauthorized setting | Device sends sealed `VideoCapabilities` + 16-hex identity; desktop maps prefs to the paired row; clamped prefs apply on reconnect and live edits change the USB encoder only (bitrate live, codec/resize/FPS as supported); unsupported/unauthorized/malformed settings fail closed unchanged; H.265 disabled honestly when hardware lacks it | PENDING hardware |
| A12 | LAN per-device video settings (#101) | Pair over LAN; verify capabilities event; edit prefs while mirroring; reconnect trusted; attempt an edit before SAS unlock | Stream-0 `0x13`/`0x14` exchange works; persisted prefs clamp/apply after unlock/SAS; live edits apply only on the matching LAN leg; locked/unsupported/malformed settings fail closed unchanged | PENDING hardware |

### Android 11–12 (pre-13 notification permission)

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| P1 | Permission flow | Start capture without POST_NOTIFICATIONS prompt | Screen mirroring starts; audio/projection denial paths as A1 | PENDING hardware |
| P2 | Trust receiver | First LAN pairing | Trust notification/receiver path works on pre-33 | PENDING hardware |
| P3 | Clipboard/notifications/files | Same as A3–A5 | Same expected results | PENDING hardware |
| P4 | Keyboard/modifiers/Unicode | Same as A8 | Same expected results | PENDING hardware |
| P5 | Video codec/quality settings | Same as A9 | Same expected results | PENDING hardware |
| P6 | USB + LAN per-device video settings (#101) | Same as A11/A12 | Same expected results | PENDING hardware |

### iOS

| # | Check | Steps | Expected | Status |
|---|---|---|---|---|
| I1 | Scope honesty | Open desktop with iOS peer context | iOS remains Year-2 read-only skeleton; iOS LAN pairing/capture not claimed by this build | PENDING hardware (out of Phase 2 scope) |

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
