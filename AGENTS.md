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
- When a feature status changes, update `CHANGELOG.md`, `docs/Build Progress.md`, and `docs/PHASE_2_LAN_PROTOCOL.md` together.

## Security rules
- No plaintext transport mode.
- No custom crypto.
- No private keys in SQLite.
- No telemetry without explicit opt-in.

## Repository lineage
- Local `master` is a snapshot lineage with no shared history with `origin/master` (whose full history stops at #56). Until the histories are reconciled, base PRs on `work/master` (pushed from local `master`), not `origin/master`.

## Skills

Skills are installed globally (including `~/.agents/skills/` and
`~/.config/opencode/skills/`). Load one with the `skill` tool; the tool's
description lists the currently installed names. If a task matches a skill,
follow its workflow.

- New feature / significant change → `grill-with-docs` → `to-spec` → `to-tickets` → `implement-spec` (or `implement`); drive code with `tdd`
- Unclear or underspecified ask → `grill-with-docs` (in a repo) or `grill-me` / `grilling`
- Bug / failure / unexpected behavior → `diagnosing-bugs`
- Security-sensitive work (crypto, transports, key handling, sessions) → apply the Security rules above; run `code-review` before merging
- Review before merge → `code-review` (Standards + Spec) or `ponytail-review`
- Refactor / readability → `ponytail`, guided by `karpathy-guidelines`
- Architecture / interface design → `codebase-design`; domain language → `domain-modeling`
- Complexity audit / removal → `improve-codebase-architecture`; prototype → `prototype`
- Codebase questions / architecture trace → `graphify`
- Docs → `perfect-docs`; writing agent-facing docs → `writing-for-agents`
- PR body → `pr`; retrospective → `retro`
- Memory → `memory-discipline`; save/recall/recap/forget via `remember`, `recall`, `recap`, `lesson`, `forget`
- Git safety hooks / pre-commit setup → `git-guardrails-claude-code`, `setup-pre-commit`

Do not log secrets or session keys.

## OpenCode usage
- Use plan mode for planning and decomposition.
- Use build mode for implementation.
- Use Ponytail-style minimalism checks on every feature task.
## Agent skills

### Issue tracker

GitHub Issues in `Darkshadow-01/openmirror` via the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Default five-role vocabulary (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `GLOSSARY.md` + `docs/adr/` at repo root. See `docs/agents/domain.md`.
