# OpenMirror Documentation

Source of truth for the OpenMirror project, read in this order (per `AGENTS.md`):

| # | Document | Purpose |
|---|----------|---------|
| 1 | [PRD](PRD) | Product requirements: personas, features (F1–F7), user stories, goals, metrics |
| 2 | [TRD](TRD) | Technical requirements: stack, architecture flows, auth/security model, engineering rules |
| 3 | [App_Flow](App_Flow) | UX: user journeys, navigation map, core screens, user states |
| 4 | [Backend_Schema](Backend_Schema) | SQLite schema (local + relay tables), relationships, key decisions |
| 5 | [Implementation_Plan](Implementation_Plan) | 12-phase build sequence, deliverables, milestones M1–M12 |

## Current scope

The current tree ships the Android-over-USB mirroring core plus the Phase 2 LAN
continuity stack and Phase 3 desktop audio:

- **USB core:** ADB deploy (including Android 11+ wireless debugging
  pairing-code bootstrap), X25519 + ChaCha20-Poly1305 E2E, H.264 mirroring,
  touch/key/keycode/scroll/Rotate/screenshot, SAS verify/reject, the single-surface
  desktop UI, and the local SQLite `app_settings` schema.
- **Dynamic orientation/rotation:** physical device rotation and the desktop
  Rotate action update frame dimensions, layout, and proportional touch mapping
  over USB and LAN; the Android helper applies absolute quarter-turns and
  resizes capture/encoders on display changes, and `get_capabilities` reports
  `rotate: true` (hardware cross-language verification pending).
- **LAN continuity:** desktop `quinn` peer and Android `kwik` server, opt-in LAN
  exposure (loopback-only USB default), mDNS discovery,
  TOFU pairing with OS-keychain pins, live automatic USB↔LAN handoff (USB unplug
  falls back to a live or saved pinned LAN leg without dropping the session, USB
  reconnect attempts promotion, failed promotion returns to LAN, successful
  promotion re-keys, and `transport:handoff` updates UI/audit state), desktop→phone
  clipboard send, notification mirroring with quick reply, resumable SHA-256 file
  transfer, end-to-end LAN input control (desktop send over channel 3 plus
  Android receive/dispatch to the shell-UID injector), and SAS-gated trusted device
  controls (screen off, stay awake, power and volume keys) where the Android helper/OEM supports them.
- **Audio:** Opus 48 kHz desktop playback with jitter buffer/PLC, output-device,
  volume and mute controls, and closed-loop ABR feedback.
- **LAN video:** Android encrypted QUIC stream-1 frames from a dedicated LAN
  encoder with bounded non-blocking queue and closed-loop ABR (#84, isolated
  from the USB encoder), and desktop receive/render (#81) through the existing
  decode/Canvas2D-or-native pipeline with strict fail-closed validation.
- **Headless CLI v0:** the `openmirror` binary links core for encrypted
  connect/disconnect/status, redacted `diagnose`, SAS-gated input
  tap/key/scroll/device (USB only), screenshot, stable `--json`, and shell
  completions; see [CLI.md](CLI.md).

`get_capabilities` reports `lan`, `audio`, `video` (ffmpeg builds),
`clipboard_sync`, `notifications`, `file_transfer`, `control`, and `rotate` true;
`ios_control` remains false. USB mirroring remains the active desktop
path; desktop LAN video receive/render, desktop LAN input send over authorized
channel 3, Android LAN control receive/dispatch, and dynamic orientation/rotation
are implemented.
Pending/deferred: hardware smoke verification (including real USB unplug/replug
promotion/fallback; host-only 2026-12-24 evidence is recorded in
[PHASE_2_HARDWARE_SMOKE_RESULTS.md](PHASE_2_HARDWARE_SMOKE_RESULTS.md)), the iOS
read-only companion (Swift modules only, no Xcode project), the rest of the
Phase 9 CLI surface (gRPC, devices/sessions), and the Year-2 relay.
Features described in the source-of-truth
documents beyond this scope are plans, not shipped behavior.

## Working documents

| Document | Purpose |
|----------|---------|
| [CLI.md](CLI.md) | Headless `openmirror` CLI v0: commands, SAS trust flow, JSON shapes, exit codes, completions |
| [PROTOCOL_V0.md](PROTOCOL_V0.md) | Wire protocol v0 contract (USB + LAN): framing, AEAD, frame types, streams, capability registry, bounds; machine-readable capabilities in `protocol/v0/capabilities.json` |
| [Build Progress.md](Build%20Progress.md) | Running log of completed work, technical debt, current blockers |
| [security-model.md](security-model.md) | Threat model / security model: adversary-to-mitigation table per trust boundary, per-OS key storage, Linux caveat, helper token, files, planned relay |
| [PHASE_2_HARDWARE_SMOKE.md](PHASE_2_HARDWARE_SMOKE.md) | Phase 2 per-OS / per-device hardware smoke checklist (all rows pending hardware) |
| [PHASE_2_HARDWARE_SMOKE_RESULTS.md](PHASE_2_HARDWARE_SMOKE_RESULTS.md) | Completed host-only verification record for the hardware checklist: environment/device availability, automated suites, measured host latency/transfer results, row-by-row pending prerequisites |
| [PHASE_2_LAN_PROTOCOL.md](PHASE_2_LAN_PROTOCOL.md) | Phase 2 LAN wire specification: mDNS/QUIC contract, handoff, codecs, and per-phase status |
| [PHASE_3_DESKTOP_PACKAGING.md](PHASE_3_DESKTOP_PACKAGING.md) | Phase 3 desktop packaging matrix, release scripts, and target-OS verification steps |
| [PHASE_4_MACOS_IOS.md](PHASE_4_MACOS_IOS.md) | Phase 4 macOS/iOS companion design (Swift modules; Xcode signing and device builds run on macOS) |
| [Mirror_View_Plan.md](Mirror_View_Plan.md) | iPhone Mirroring-style device-frame presentation plan, phases D1–D8 — executed and pending release (see `CHANGELOG.md` → `## Unreleased`; the plan's "not approved for execution" header is retained as historical) |
| [Cross_Platform_Blueprint.md](Cross_Platform_Blueprint.md) | Approved cross-platform architecture and rollout blueprint (reference experience, stack, phasing) |
| [compatibility.md](compatibility.md) | Device compatibility matrix, platform requirements, the M10 latency table (host measurements vs Phase 10 stage-budget targets), and the OBS / streaming capture story (window-capture setup, F4.10 purity scope) |
| [Privacy_Policy.md](Privacy_Policy.md) | Canonical privacy policy text: desktop and Android storage, retention, and deletion (no in-app parity test currently exists) |
| [Agent_Framework.md](Agent_Framework.md) | Agent system: shared 12-section prompt structure, mandatory Reality Check block, handoff matrix, skills map, provenance |
| [Competitive_Research.md](Competitive_Research.md) | Wave 3 C4 competitive research: scrcpy user evidence, pricing/packaging, GDPR/EU, desktop distribution channels, iOS options — cited + confidence-labeled, feeds C1 and C2 |

## Conventions

- Core docs (`PRD`, `TRD`, `App_Flow`, `Backend_Schema`, `Implementation_Plan`) intentionally have no
  file extension; newer documents use `.md`.
- Section numbers (e.g. `2.7`, `3.3`, `6.2`) are cross-referenced between documents — never renumber.
- Feature IDs (`F4.9`), story IDs (`US-015`), milestones (`M1`) and phase numbers are stable references.
- Plans in this directory marked "not approved for execution" are planning artifacts only; changing the
  phase plan in `Implementation_Plan` requires explicit approval (AGENTS.md).
