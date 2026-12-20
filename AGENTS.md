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

## Skills

Installed globally in `~/.config/opencode/skills/<name>/SKILL.md` (48 skills from
`trailhq/Trail-Code`, `addyosmani/agent-skills`, `DietrichGebert/ponytail`,
`multica-ai/andrej-karpathy-skills`, `nextlevelbuilder/ui-ux-pro-max-skill`,
`tt-a1i/archify`, `pbakaus/impeccable`, `Leonxlnx/taste-skill` and
`cathrynlavery/diagram-design`; shared across all projects). Load them with the `skill` tool.

- If a task matches a skill, load it with the `skill` tool before acting, and
  follow its workflow exactly — no partial application.
- Match intent to skill automatically:
  - New feature / significant change → `spec-driven-development` →
    `planning-and-task-breakdown` → `incremental-implementation` +
    `test-driven-development`
  - Unclear or underspecified ask → `interview-me`, then re-map
  - Bug / failure / unexpected behavior → `debugging-and-error-recovery`
  - Security-sensitive work (crypto, transports, key handling, sessions) →
    `security-and-hardening` — non-negotiable before merging
  - Review before merge → `code-review-and-quality`
  - Refactor / readability → `code-simplification`, guided by `karpathy-guidelines`
  - Smallest correct implementation → `ponytail`
  - Architecture / interface design → `api-and-interface-design` +
    `documentation-and-adrs`
  - Performance → `performance-optimization`
  - Production readiness / launch → `shipping-and-launch`
  - Architecture / docs diagrams → `archify` (explorable HTML from the docs
    specs) or `diagram-design` (40+ diagram types, Mermaid/.drawio import)
  - UI work on platform screens → `frontend-ui-engineering` + `ui-ux-pro-max`;
    polish/critique via `impeccable`; anti-slop web UI via `design-taste-frontend`
  - Complexity audit / removal → `simplify-codebase`; weak-test audit → `test-value`
- Do not log secrets or session keys.

## OpenCode usage
- Use plan mode for planning and decomposition.
- Use build mode for implementation.
- Use Ponytail-style minimalism checks on every feature task.