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