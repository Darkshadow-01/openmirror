# Phase 2 Hardware Smoke Verification Record

Status: **50/50 hardware checklist rows are PENDING (not run)**. This host has no
physical Android device, no macOS/Windows/iOS host, no live LAN peer, and no
display-session hardware run. Nothing below marks a hardware row as passed. It
records the automated/loopback evidence that was runnable on 2026-12-24 against
the then-current 36-row snapshot, plus the exact prerequisites still blocking
each of the current 50 rows in
[PHASE_2_HARDWARE_SMOKE.md](PHASE_2_HARDWARE_SMOKE.md). Rows added when syncing
to the 50-row checklist (L11, L12, M6, W6, A12–A15, P8–P10 and the renumbered
A9/A10/A11 and P5/P6/P7 entries) were not part of that run's results; all remain
PENDING with host-only evidence listed where it exists.

Executable evidence runner: [`scripts/hardware-smoke-evidence.sh`](../scripts/hardware-smoke-evidence.sh)
(writes its transcript to `target/hardware-smoke-evidence.log`; exits non-zero
when a runnable automated step fails; it never marks checklist rows as passed).

## Environment (2026-12-24)

| Item | Value |
|---|---|
| Host OS | Fedora Linux 45.20261223.0 (Kinoite), x86_64, kernel `7.3.10-300.fc45.x86_64` |
| Session | Wayland (`XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY=wayland-1`), `DISPLAY=:0` |
| CPU / GPU / power | AMD Ryzen 5 3550H with Radeon Vega Mobile Gfx (8 cores); NVIDIA GeForce GTX 1650 (Vulkan); AC |
| Attached Android device | **none** — `adb devices -l` returned no device (Android Debug Bridge 1.0.41) |
| Other test hosts | macOS, Windows, and physical iOS: **none available**; no X11 host run |
| Local FFmpeg feature tests | **skipped** — `pkg-config` finds no `libavcodec.pc` and `FFMPEG_DIR` is unset; the local Flatpak SDK FFmpeg is built `--disable-decoder=h264` |

## Executed host-only evidence (2026-12-24)

The procedure below ran across 2026-12-24 (started 17:30 UTC), using
[`scripts/hardware-smoke-evidence.sh`](../scripts/hardware-smoke-evidence.sh)
and a separate desktop-bench rerun after the outer 15-minute command timeout
stopped the combined run during the final step. Every automated step that ran
passed; the one hardware-dependent local step (`ffmpeg` feature tests) was
skipped and is listed as pending below.

| Step | Result | Measured details |
|---|---|---|
| `cargo fmt --check` | PASS (2 s) | clean |
| Desktop frontend `npm ci && npm run lint && npm run build` | PASS (48 s) | 187 packages installed; `tsc --noEmit`; Vite built `dist/` (1,513 modules) |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (15 s) | clean after building `crates/desktop/dist` first |
| `cargo test --workspace` | PASS (74 s) | **424 passed, 0 failed, 1 ignored**; ignored test is `crypto::keystore::tests::keyring_native_round_trips_identity` (needs a running Secret Service) |
| `cargo test -p openmirror-desktop --features ffmpeg` | SKIPPED | `libavcodec.pc` not found and `FFMPEG_DIR` unset; local Flatpak SDK FFmpeg is `--disable-decoder=h264` |
| `./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest` | PASS (15 s) | `BUILD SUCCESSFUL`; **26 suites / 137 JVM tests, 0 failures, 0 errors, 0 skipped**; debug APK assembled |
| `npx playwright test` (all flows) | PASS with 1 flaky retry (4.5 min) | **122 tests: 121 passed, 1 flaky** (`mirror-view-validation.spec.ts` DPR 100% failed first attempt `backW=278` vs `339`, passed on retry); 0 failed, 0 skipped |
| `cargo build -p openmirror-desktop --features test-bridge --bin openmirror-test-bridge` | PASS (43 s) | bridge built |
| `OPENMIRROR_REQUIRE_REAL_BACKEND=1 npx playwright test tests/flows/real-backend.spec.ts` | PASS (67 s) | **6 passed** (SQLite persistence, loopback QUIC events/clipboard/quick reply/file/unplug, denial, audio persistence, 312,000-byte multi-chunk transfer) |
| `cargo bench -p openmirror-core --bench latency` (full) | PASS (35 s) | measured table below; loadavg `14.62 18.41 18.72`, AC |
| `cargo bench -p openmirror-desktop --bench latency` (full, rerun) | PASS | measured table below; loadavg `15.94 17.88 18.27`, AC; compiled build reused after combined-run timeout |

The combined runner finished every step except the desktop bench inside the
15-minute wrapper limit; that bench was rerun directly and passed. No
automated step failed. Playwright's DPR 100% flake passed on its automatic
retry and is reported as flaky, not silently as a clean first pass. The
host-only `npm ci` output also reported 2 npm audit vulnerabilities (1
moderate, 1 critical); no dependency changes were made here.

## Hardware checklist results

Date for every row: **2026-12-24** (the prior 36-row snapshot run). Rows added
for checklist parity were not part of that run and carry no run-specific
host/device result beyond the host-only automated evidence named in each row.
"Linux host" means the environment above; a Linux row is not a hardware pass
because no Android device was attached and the real Tauri/WebView/display path
was not exercised end-to-end.

### Linux — Wayland (KDE Plasma) and X11

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| L1 | Launch + real Tauri IPC | Linux host (Wayland; no X11 run) | none attached | PENDING | Physical Android device + live desktop display/session. Host-only: `real-backend.spec.ts` real SQLite settings across reload through bridge; Playwright flows; no real Tauri window run. |
| L2 | mDNS discovery | Linux host | none attached | PENDING | Physical Android device advertising on live LAN + multicast-capable network. Host-only: core discovery unit tests and Android `LanDiscoveryTest`; no live mDNS across hosts. |
| L3 | First pairing SAS + keychain | Linux host | none attached | PENDING | Physical device + real Secret Service/KWallet store. Host-only: core pairing tests with in-memory `PeerPinStore`; JVM `DesktopTrustTest`/`HandshakeVectorTest`; no OS keychain write. |
| L4 | Reject / changed key | Linux host | none attached | PENDING | Physical device + OS keychain store. Host-only: core pairing reject/no-pin and changed-key fail-closed tests; JVM `DesktopTrustTest`. |
| L5 | Clipboard both ways | Linux host | none attached | PENDING | Physical device + real OS clipboard/focus permissions. Host-only: `fault_injection.rs` lossy-loopback clipboard; desktop loopback clipboard/echo-guard tests; `real-backend.spec.ts` clipboard/duplicate drop; `continuity-flows.spec.ts` browser permission paths. |
| L6 | Notifications + quick reply | Linux host | none attached | PENDING | Physical device + notification-listener access + real desktop notification permission. Host-only: desktop loopback quick-reply tests; `real-backend.spec.ts` loopback notification/quick reply; Android JVM protocol/control tests; no OS notification daemon run. |
| L7 | File transfer both ways | Linux host | none attached | PENDING | Physical device + real storage for both directions and cancel/tamper. Host-only: `real-backend.spec.ts` 312,000-byte multi-chunk drag-drop verified over loopback QUIC; Rust tampered-hash `.part` cleanup/oversized-header+chunk rejection; Android `FileTransferTest`. |
| L8 | Unplug / reconnect during mirror | Linux host | none attached | PENDING | Physical USB cable + Android device + live LAN AP. Host-only: desktop loopback USB unplug fallback/saved-pin reconnect/failed promotion/successful promotion rekey/idle on LAN loss; `fault_injection.rs` abrupt close fails `recv` promptly; Android `HandoffTest`. |
| L9 | Lossy Wi-Fi | Linux host | none attached | PENDING | Physical Android device over real lossy Wi-Fi. Host-only: `fault_injection.rs` drops every 4th UDP relay datagram in both directions while clipboard/heartbeat/16 KiB file chunk still arrive. |
| L10 | Permission denied | Linux host | none attached | PENDING | Physical device + real desktop notification/clipboard denial prompts. Host-only: `real-backend.spec.ts` clipboard denial keeps RAM-only history; `continuity-flows.spec.ts` notification/clipboard denials fail honestly; Android `PermissionDeniedContractTest`. |
| L11 | Per-device video settings UI + persistence (#101) | Linux host | none attached | PENDING | Physical Android device reporting real codecs + desktop display dialog + SQLite restart. Host-only: JVM `VideoCapabilitiesWireTest` settings-vs-advertised-support cases; desktop `video_settings_from_prefs` validation/rejection tests; `real-backend.spec.ts` real SQLite video prefs persistence/rejection; Playwright `paired-devices.spec.ts` capability disabled states/limits and prefs persistence with mocked IPC; no real hardware capability report or settings dialog session. |
| L12 | Live USB + LAN video settings apply/clamp (#101) | Linux host | none attached | PENDING | Physical Android device over USB + live LAN with hardware encoders. Host-only: desktop loopback `loopback_lan_video_capabilities_negotiate_and_apply_live_settings` (0x13/0x14 clamp/live apply) and `lan_video_capabilities_are_ignored_until_sas_confirmed`; `video_prefs_map_fail_closed_and_usb_identity_binds_capabilities`; core `lan_video.rs` stream-0 `0x13`/`0x14` exchange and `android_wire_contract.rs` USB video parity markers; JVM `VideoCapabilitiesWireTest`/`LanVideoContractTest`; no real encoder apply or USB/LAN cross-wiring run. |

### macOS

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| M1 | Launch + local network permission | Linux host only; macOS host required | none attached | PENDING | macOS 12+ host + physical Android device + live LAN. Not runnable here; no macOS host exists. |
| M2 | Keychain pins | Linux host only; macOS host required | none attached | PENDING | macOS host + physical device + real Keychain. Host-only pairing logic is covered by core/JVM tests with in-memory pins; Keychain persistence is untested. |
| M3 | Clipboard + notifications | Linux host only; macOS host required | none attached | PENDING | macOS host + physical device + OS permission prompts. No macOS run. |
| M4 | File transfer | Linux host only; macOS host required | none attached | PENDING | macOS host + physical device + real storage. No macOS run. |
| M5 | Unplug / LAN drop | Linux host only; macOS host required | none attached | PENDING | macOS host + physical USB/LAN hardware. No macOS run. |
| M6 | Per-device video settings UI + live USB/LAN apply (#101) | Linux host only; macOS host required | none attached | PENDING | macOS host + physical Android device + real codec reports/SQLite restart. Host-only shared coverage listed for L11/L12; no macOS run. |

### Windows

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| W1 | Launch + firewall prompt | Linux host only; Windows host required | none attached | PENDING | Windows 10+ host + physical Android device + live LAN/firewall prompt. Not runnable here; no Windows host exists. |
| W2 | Credential Manager pins | Linux host only; Windows host required | none attached | PENDING | Windows host + physical device + real Credential Manager. Host-only pin logic covered with in-memory store; no Windows run. |
| W3 | Clipboard + notifications + quick reply | Linux host only; Windows host required | none attached | PENDING | Windows host + physical device + OS notification/clipboard permissions. No Windows run. |
| W4 | File transfer | Linux host only; Windows host required | none attached | PENDING | Windows host + physical device + real storage. No Windows run. |
| W5 | Unplug / LAN drop | Linux host only; Windows host required | none attached | PENDING | Windows host + physical USB/LAN hardware. No Windows run. |
| W6 | Per-device video settings UI + live USB/LAN apply (#101) | Linux host only; Windows host required | none attached | PENDING | Windows host + physical Android device + real codec reports/SQLite restart. Host-only shared coverage listed for L11/L12; no Windows run. |

### Android 13+ (stock, runtime notification permission)

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| A1 | Permission denial paths | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device; deny `POST_NOTIFICATIONS`/`RECORD_AUDIO`/MediaProjection. Host-only: Android JVM `PermissionDeniedContractTest`, `CapabilityRegistryTest`; `real-backend.spec.ts` desktop clipboard denial. |
| A2 | Trust notification / first pairing | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + notification permission + live LAN. Host-only: JVM `DesktopTrustTest`, `HandshakeVectorTest`, `TrustReceiverContractTest`; core pairing tests. |
| A3 | Clipboard echo guard | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + desktop + real clipboard. Host-only: JVM `ClipboardEchoGuardTest`; Rust loopback/real-backend duplicate clipboard checks. |
| A4 | Notification listener + quick reply | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + notification-listener access + messaging app. Host-only: JVM protocol/control tests; desktop loopback quick-reply tests; no real notification listener. |
| A5 | File transfer receive/send | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + real storage both ways. Host-only: JVM `FileTransferTest`; real-backend 312,000-byte loopback multi-chunk transfer; Rust tamper/cancel cleanup tests. |
| A6 | LAN audio (Phase 3) | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device; observe audio state with capture allowed/denied and API constraint. Host-only: JVM capability/audio wiring tests; Rust loopback audio decode/ABR tests. Runtime availability on real capture hardware is unverified. |
| A7 | Reconnect / unplug | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + USB + live Wi-Fi. Host-only: Rust handoff/fallback/rekey tests, `fault_injection.rs`; JVM `HandoffTest`. |
| A8 | Keyboard, modifiers, repeat, Unicode | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android 13+ device + focused app over USB/LAN. Host-only: JVM `KeyInjectionTest`, `InjectorProtocolTest`; Rust encrypted USB/LAN modifier/character/repeat/text tests; Playwright `keyboard-input.spec.ts` with mocked IPC. |
| A9 | Trusted device controls | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android device + OEM/API support for screen-off, stay-awake, power/volume; controls denied before SAS. Host-only: desktop `send_device_control` SAS/unverified/unknown-action/missing-session tests in `commands/input.rs`; Playwright `u2-controls.spec.ts` menu rows/stay-awake toggle/capability-off disable/forced-click drop; JVM `LanControlDispatchTest`; no physical OEM/API effect. |
| A10 | Video codec/quality settings | Linux host (build/JVM only) | none attached | PENDING | Physical Android 13+ device + hardware codecs; real MediaCodec probe/live apply. Host-only: JVM `VideoEncodingTest`, `VideoCapabilitiesWireTest`, `CapabilityNegotiationTest`; Rust golden-vector/contract tests; no hardware encode/decode. |
| A11 | USB audio parity | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11+ device with `RECORD_AUDIO` granted (and denied/API<29 path). Host-only: JVM `UsbAudioWireTest`; Rust encrypted USB audio reader/Opus/ABR tests; no real capture playback. |
| A12 | Wireless ADB first setup | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android 11+ phone + same-LAN Wi-Fi + real `adb pair`/`adb connect` and server APK deploy. Host-only: `crates/core/src/transport/adb.rs` `wireless_fake_adb` unit tests (fake adb success, wrong/expired code, unreachable device/pairing dialog, connect failure + cleanup, missing/outdated adb, invalid host/ports/code, flag-injection guard, already connected); Playwright `wireless-debugging.spec.ts` pairing form/error paths with mocked IPC; no real phone or wireless ADB. |
| A13 | Optional physical HID (UHID) | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android kernel/OEM with `/dev/uhid` + session toggle + focused app/game. Host-only: JVM `UhidInputTest` (no device before enable, rollback when `/dev/uhid` missing, keyboard/relative-mouse reports, keymap, destroy), `InjectorProtocolTest`, `LanControlDispatchTest`; `android_wire_contract.rs` variant 9/10 and `commands/input.rs` `send_input_mode`/`send_relative_mouse` SAS/range tests; Playwright `u2-controls.spec.ts` mode toggle/relative mouse/disable; no real HID enumeration. |
| A14 | USB per-device video settings (#101) | Linux host (build/JVM only) | none attached | PENDING | Physical Android device over USB + SAS + sealed capabilities/identity + real encoder. Host-only: desktop `video_prefs_map_fail_closed_and_usb_identity_binds_capabilities` (prefs validation, USB capabilities/identity bind/clear); core `android_wire_contract.rs` `usb_video_parity_markers_are_wired` plus sealed capability/identity wire tests; JVM `VideoCapabilitiesWireTest`; `real-backend.spec.ts` real SQLite prefs persistence/rejection; no live USB encoder or malformed sealed frame on device. |
| A15 | LAN per-device video settings (#101) | Linux host (build/JVM only) | none attached | PENDING | Physical Android device over live LAN + capabilities event + SAS unlock. Host-only: desktop loopback `loopback_lan_video_capabilities_negotiate_and_apply_live_settings` and `lan_video_capabilities_are_ignored_until_sas_confirmed`; core `lan_video.rs` stream-0 `0x13`/`0x14` exchange; JVM `VideoCapabilitiesWireTest`/`LanVideoContractTest`; no real LAN leg or hardware H.265. |

### Android 11–12 (pre-13 notification permission)

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| P1 | Permission flow | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device; verify mirroring starts without `POST_NOTIFICATIONS` and audio/projection denial paths. |
| P2 | Trust receiver | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device + live LAN; JVM `TrustReceiverContractTest` only covers source contract/wire, not the runtime receiver path. |
| P3 | Clipboard/notifications/files | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device + desktop; host-only loopback/JVM coverage listed for A3–A5. |
| P4 | Keyboard/modifiers/Unicode | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device; host-only injection coverage listed for A8. |
| P5 | Trusted device controls | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device; same as A9; record OEM/API support for screen-off and `svc power stayon`. Host-only control coverage listed for A9. |
| P6 | Video codec/quality settings | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device + hardware codecs; host-only codec-planning/wire coverage listed for A10. |
| P7 | USB audio parity | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device with `RECORD_AUDIO` granted (and denied/API<29 path); host-only USB audio coverage listed for A11. |
| P8 | Wireless ADB first setup | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android 11–12 device + same-LAN Wi-Fi; host-only fake-adb/Playwright coverage listed for A12; no real phone. |
| P9 | Optional physical HID (UHID) | Linux host (build/JVM/browser mocks) | none attached | PENDING | Physical Android 11–12 device/kernel; host-only UHID coverage listed for A13; record OEM `/dev/uhid` availability. |
| P10 | USB + LAN per-device video settings (#101) | Linux host (build/JVM only) | none attached | PENDING | Physical Android 11–12 device over USB + LAN; host-only per-device video settings coverage listed for A14/A15. |

### iOS

| # | Check | Host OS tested | Device tested | Status | Prerequisites / host-only automated evidence |
|---|---|---|---|---|---|
| I1 | Scope honesty | Linux host only | none | PENDING | macOS/Xcode + iOS context required; out of Phase 2 scope. The tree has Swift iOS modules only (no Xcode project); this record claims no iOS pairing/capture. |

## Measured latency (host lower bounds only)

All numbers are host-only stage measurements (synthetic H.264-sized plaintext
frames, loopback transport where applicable), not end-to-end device latency.
Full output and environment details are above; the same run is summarized in
[compatibility.md](compatibility.md#latency-m10-stage-measurements).

### Core receive path (full, n=2000, TCP loopback n=500, loadavg 14.62 18.41 18.72)

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| wire_decode_pframe | P-frame 32 KiB | 2000 | 0.045 | 0.074 | 0.090 | 0.134 |
| wire_decode_keyframe | keyframe 256 KiB | 2000 | 0.292 | 0.428 | 0.640 | 1.184 |
| video_decrypt_pframe | P-frame 32 KiB | 2000 | 0.022 | 0.026 | 0.035 | 0.187 |
| video_decrypt_keyframe | keyframe 256 KiB | 2000 | 0.181 | 0.220 | 0.322 | 0.884 |
| receive_path_pframe | P-frame 32 KiB | 2000 | 0.085 | 0.097 | 0.128 | 0.407 |
| receive_path_keyframe | keyframe 256 KiB | 2000 | 0.820 | 1.338 | 1.783 | 2.773 |
| tcp_loopback_one_way | P-frame 32 KiB on 127.0.0.1 | 500 | 0.025 | 0.033 | 0.047 | 0.473 |

| Composed cross-check | decode part (ms) | decrypt part (ms) | parts sum (ms) | total (ms) |
|---|---:|---:|---:|---:|
| receive_path_pframe (P50) | 0.071 | 0.027 | 0.098 | 0.097 |
| receive_path_keyframe (P50) | 0.626 | 0.708 | 1.333 | 1.338 |

### Desktop render stages (full, 1080p NV12/RGBA, loadavg 15.94 17.88 18.27)

GPU adapter: NVIDIA GeForce GTX 1650 (DiscreteGpu, Vulkan); AC power.

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| gpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 + readback | 200 | 4.742 | 6.621 | 8.968 | 12.781 |
| surface_composite_nv12 | 1080p NV12 upload → GPU composite → GPU wait (offscreen, no present) | 200 | 1.252 | 1.784 | 2.746 | 3.300 |
| cpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 (std threads, no GPU) | 2000 | 3.869 | 7.427 | 10.531 | 19.223 |
| frame_queue_push_pop | 1080p frame handle (no pixel copy) | 2000 | 0.000 | 0.000 | 0.000 | 0.001 |

Process memory reported by the bench (harness only, not full Tauri/WebView app):
before stages VmRSS 3,968 kB / VmHWM 3,968 kB; after stages VmRSS 120,696 kB /
VmHWM 461,500 kB. Present/display latency, WebView `putImageData` fetch cost,
capture/encode, real USB/Wi-Fi transport, H.264 decode, and full-app RSS remain
**PENDING hardware/display**; no end-to-end USB ≤15 ms or LAN ≤55 ms number is
claimed from these host-only tables.

## File transfer and fault-injection results

- **Real-backend loopback file transfer (Playwright, passed):** `multi-chunk drag-drop file transfer streams and verifies over loopback QUIC` in `crates/desktop/tests/flows/real-backend.spec.ts` sent a **312,000-byte** file (`"openmirror-multichunk-".repeat(13_000)`, > 256 KiB) in 7.5 s test elapsed (includes browser/bridge harness; not a throughput measurement); the UI showed `Sent · SHA-256 verified` and the fake device received identical bytes. This is loopback functional evidence, not a hardware transfer time or throughput.
- **Fault injection (Rust, passed):** `crates/core/tests/fault_injection.rs` drops every 4th UDP relay datagram in both directions and still delivers clipboard, heartbeat, and a 16 KiB file chunk; abrupt close ends the active video stream without waiting for an idle timeout; oversized/malformed payloads fail closed.
- **Tamper/cancel/oversize cleanup (Rust + Android JVM, passed):** loopback runtime rejects tampered incoming files and removes `.part`, rejects oversized header/chunk payloads, and resumes partial transfers after reconnect; Android `FileTransferTest` passes.
- **Pending hardware results:** physical USB/LAN transfer time and throughput, real Android storage writes/cancel cleanup on device, and lossy real Wi-Fi file transfer are **PENDING** (rows L7, L9, A5, P3, M4, W4). No throughput number is claimed.

## Remaining unverified hardware claims

- All 50 checklist rows above (the 2026-12-24 host run covered the prior 36-row
  snapshot; added rows have no hardware run); real cross-language QUIC (`quinn` desktop ↔ `kwik` Android),
  live mDNS across hosts/interfaces, OS keychain persistence, OS clipboard/notification
  prompts/focus, Android runtime permissions/capture, MediaCodec H.264/H.265
  encode/decode and hardware fallback, live ABR/bitrate apply, real USB unplug/replug
  promotion/fallback timing, and Wi-Fi loss remain pending physical hardware.
- Local `ffmpeg`-feature desktop tests and hardware H.264 decode are **skipped/pending**
  on this host (no `libavcodec.pc`; Flatpak SDK has no H.264 decoder). Upstream CI
  compiles/runs `desktop-ffmpeg` on Ubuntu, but that is CI evidence, not this host run.
- No failed hardware rows exist in this run because no hardware rows executed. If a
  later physical-device run fails a row, file a follow-up issue with OS/device/version,
  reproduction steps, expected/actual, logs/screenshots, and link it from the checklist.
