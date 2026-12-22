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

The current tree implements the Android-over-USB core: ADB USB deploy, X25519 +
ChaCha20-Poly1305 E2E, H.264 mirroring, touch/key/keycode/scroll/rotate/screenshot,
SAS verify/reject, and the local SQLite `app_settings` schema, plus the Phase 2a
append-only wire protocol types/codecs/golden vectors (no transport/runtime yet).
Features described in the source-of-truth documents beyond that core (iOS,
WiFi/QUIC, audio/clipboard runtime, privacy/trust extras, onboarding/tray
extras) are deferred and not present in the current build. A headless
`openmirror` CLI v0 is included for encrypted connect/disconnect/status,
input tap/key/scroll, and screenshot; see [CLI.md](CLI.md).

## Working documents

| Document | Purpose |
|----------|---------|
| [CLI.md](CLI.md) | Headless `openmirror` CLI v0: commands, SAS trust flow, JSON shapes, exit codes, completions |
| [Build Progress.md](Build%20Progress.md) | Running log of completed work, technical debt, current blockers |
| [PHASE_2_HARDWARE_SMOKE.md](PHASE_2_HARDWARE_SMOKE.md) | Phase 2 per-OS / per-device hardware smoke checklist (all rows pending hardware) |
| [Mirror_View_Plan.md](Mirror_View_Plan.md) | iPhone Mirroring-style device-frame presentation plan, phases D1–D8 — executed and pending release (see `CHANGELOG.md` → `## Unreleased`; the plan's "not approved for execution" header is retained as historical) |
| [compatibility.md](compatibility.md) | Device compatibility matrix, platform requirements, the M10 latency table (host measurements vs Phase 10 stage-budget targets), and the OBS / streaming capture story (window-capture setup, F4.10 purity scope) |
| [Agent_Framework.md](Agent_Framework.md) | Agent system: shared 12-section prompt structure, mandatory Reality Check block, handoff matrix, skills map, provenance |
| [Competitive_Research.md](Competitive_Research.md) | Wave 3 C4 competitive research: scrcpy user evidence, pricing/packaging, GDPR/EU, desktop distribution channels, iOS options — cited + confidence-labeled, feeds C1 and C2 |

## Conventions

- Core docs (`PRD`, `TRD`, `App_Flow`, `Backend_Schema`, `Implementation_Plan`) intentionally have no
  file extension; newer documents use `.md`.
- Section numbers (e.g. `2.7`, `3.3`, `6.2`) are cross-referenced between documents — never renumber.
- Feature IDs (`F4.9`), story IDs (`US-015`), milestones (`M1`) and phase numbers are stable references.
- Plans in this directory marked "not approved for execution" are planning artifacts only; changing the
  phase plan in `Implementation_Plan` requires explicit approval (AGENTS.md).
