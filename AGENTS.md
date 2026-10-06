# OpenMirror Agent Instructions

## Project source of truth
Follow, in order:
1. docs/PRD
2. docs/TRD
3. docs/App_Flow
4. docs/Backend_Schema
5. docs/Implementation_Plan

## Non-negotiables
- Preserve end-to-end encryption in every session path.
- Never add cloud dependency to USB or LAN mirroring.
- Keep desktop persistence local-first using SQLite.
- Keep iOS Year 1 read-only.
- Keep Android control Year 1 only.
- Do not invent new architecture unless the current docs require it.
- Prefer the smallest correct implementation.
- Prefer stdlib, native platform APIs, and existing crates over new abstractions.
- Do not change the phase plan without explicit approval.

## Coding style
- Small modules.
- Explicit types at boundaries.
- No unnecessary traits or service layers.
- No premature generalization.
- Write tests for every new protocol, crypto, or transport behavior.
- If a shortcut is required, document it as technical debt.

## Workflow rules
- One task, one phase, one PR.
- Do not mix desktop, Android, iOS, and relay work in the same change unless the task explicitly requires it.
- Before writing code, restate the acceptance criteria.
- Before merge, run a review pass for bloat, security, and correctness.

## Security rules
- No plaintext transport mode.
- No custom crypto.
- No private keys in SQLite.
- No telemetry without explicit opt-in.
- Do not log secrets or session keys.

## OpenCode usage
- Use builder mode for implementation.
- Use reviewer mode for diff review.
- Use architect mode only for planning and decomposition.
- Use Ponytail-style minimalism checks on every feature task.

## Subagent roster (project `.opencode/agents/`)

Specialists installed from [agency-agents](https://github.com/msitarzewski/agency-agents) (MIT), converted
for OpenCode (`mode: subagent` — invoke with `@agent-name`). Pick the one matching the task; do not stack
overlapping agents on a single task.

| Task type | Agent |
|---|---|
| Rust refactors, crate/module restructuring | `@rust-refactoring-specialist` |
| Tauri desktop, IPC, packaging, signing | `@desktop-app-engineer` |
| Android Kotlin / iOS Swift app work | `@mobile-app-builder` |
| Video encode/decode, bitrate, latency | `@video-streaming-engineer` |
| Architecture decisions, trade-off analysis | `@software-architect` |
| Diff review (required before merge) | `@code-reviewer` |
| Threat modeling, security design | `@security-architect` |
| Crypto/transport code-level review | `@application-security-engineer` |
| Privacy, local-first, telemetry checks | `@privacy-engineer` |
| Latency/perf measurement vs targets | `@performance-benchmarker` |
| E2E/automation test work | `@test-automation-engineer` |
| Release/readiness evidence gates | `@reality-checker` |
| Docs, README, API reference | `@technical-writer` |
| Smallest-diff enforcement on fixes | `@minimal-change-engineer` |
| React/TS UI components (Tauri WebView) | `@frontend-developer` |
| Premium web/CSS craft (note: Laravel-oriented) | `@senior-developer` |

Workflow defaults: implementation → `@minimal-change-engineer` discipline; every diff → `@code-reviewer`;
security-sensitive paths → also `@application-security-engineer`; plans → `@software-architect`.

Skill access: subagents may load any discovered skill (explicit `skill: allow` in `opencode.json`);
mention a skill by ID (e.g. `@skill-id`) when a specialist should follow it.