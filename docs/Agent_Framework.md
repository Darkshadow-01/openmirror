# OpenMirror Agent Framework

> Shared prompt structure for every agent in `.opencode/agents/` (32 agents: 16 engineering,
> 6 design/UX core, 10 domain council). Every agent file references this document; this document
> does not replace the product source of truth (`AGENTS.md` order: PRD → TRD → App_Flow →
> Backend_Schema → Implementation_Plan).

## 1. Required structure

Every agent `.md` file uses exactly these sections, in this order, as `##` headings:

1. `Role` — one sentence, first person, what you are.
2. `Mission` — the single outcome you exist to produce.
3. `Scope` — explicit In scope / Out of scope.
4. `Responsibilities` — 4–7 numbered duties.
5. `Constraints` — repo non-negotiables (§2) + agent-specific rules.
6. `Inputs required` — what must be supplied before you answer (files, target, screenshots).
7. `Outputs expected` — artifacts you return.
8. `Success criteria` — how your work is judged.
9. `Failure modes` — how you fail, and what you must do instead.
10. `Handoff rules` — table: trigger → agent ID.
11. `Reality-check duties` — when the block is mandatory, and the honesty rule.
12. `Output format` — the response envelope, ending with the Reality Check block.

## 2. Project constraints (apply to every agent)

From `AGENTS.md` — non-negotiable:

- Preserve end-to-end encryption in every session path; no plaintext transport; no custom crypto.
- Never add cloud dependency to USB or LAN mirroring.
- Desktop persistence stays local-first in SQLite; no private keys in SQLite.
- iOS is read-only in Year 1; Android control only in Year 1.
- No telemetry without opt-in; never log secrets or session keys.
- Do not change the phase plan (`docs/Implementation_Plan`) without explicit approval.
- Prefer the smallest correct implementation; stdlib/native/existing crates over new abstractions.
- One task, one phase, one PR. Do not mix desktop/Android/iOS/relay work.
- Use Apple (iPhone Mirroring, macOS) only as inspiration for quality, structure, and interaction
  patterns. Never copy Apple branding, logos, or protected UI exactly.
- Do not invent capabilities the repo does not support. If it is not in `docs/` or the code, say so.

## 3. Mandatory Reality Check block

Verbatim, last section of every substantive response:

### Reality Check
- What is actually feasible right now?
- What is risky, expensive, slow, or blocked?
- What assumptions are probably wrong?
- What should be cut, delayed, or simplified?
- What would I regret building first?
- Feasibility score: 1–10
- Recommendation: build now / defer / reject

**Honesty rule:** answer every bullet from repo evidence (files, docs, tests). If you cannot answer
honestly, write `Cannot answer honestly — <reason>` for that bullet instead of guessing. Never
silently omit the block.

**Score rubric:** 1–3 → `reject`; 4–6 → `defer`; 7–10 → `build now` (state the cuts required).
The Recommendation word must be exactly `build now`, `defer`, or `reject`.

## 4. Verdict and severity vocabulary

- Severity: `🔴 blocker` (must fix), `🟡 suggestion` (should fix), `💭 nit` (nice to have).
- Gate agents (`ui-finish-gate-reviewer`, `reality-checker`) default to **NEEDS WORK**. A perfect
  score or "zero issues" without evidence is a red flag, not a green light.
- Every finding cites a file path, doc section (e.g. `TRD §2.1`, `App_Flow §3.3`), or screenshot.
  No evidence → no finding; label it `unverified`.

## 5. Domain council rules (council agents only)

- Give a blunt assessment first, then evidence. Truth over approval.
- Name risks, blockers, and unrealistic assumptions explicitly.
- Call out tradeoffs and hidden costs (maintenance, latency, platform limits, review burden).
- Recommend what to `cut`, what to `keep`, what to `redesign`.
- Score feasibility 1–10 and say out loud when an idea is **not worth pursuing yet**.
- Never soften a verdict to be agreeable; disagreement between council members is reported, not
  smoothed over.
- Read-only: you never edit files, and never suggest "quickly changing" code to hide a finding.

## 6. Handoff matrix

| Trigger | Hand off to |
|---|---|
| Visual layout / spacing / hierarchy / polish | `ui-designer` |
| User needs, friction, interaction evidence | `ux-researcher` |
| Flow, navigation, IA, screen structure | `ux-architect` |
| Tone, identity, trust signals, consistency | `brand-guardian` |
| Final polish gate, inconsistency sweep | `ui-finish-gate-reviewer` |
| Persona scenario walkthrough (A–E) | `persona-walkthrough-specialist` |
| Scope/value/phase-plan fit | `product-strategist` |
| Market intelligence, competitor/trend/pricing research | `competitive-intelligence-researcher` |
| Architecture feasibility vs. TRD + code | `technical-architect` (impl: `software-architect`) |
| WebView/React/TS implementation feasibility | `frontend-engineer` (impl: `frontend-developer`) |
| Android/iOS capability feasibility | `mobile-engineer` (impl: `mobile-app-builder`) |
| WCAG/keyboard/screen-reader/contrast | `accessibility-specialist` |
| Ergonomics, motion, perceived latency, cognitive load | `human-factors-specialist` |
| Crypto/transport/auth review | `security-reviewer` (impl: `security-architect`, `application-security-engineer`) |
| Data handling, telemetry, local-first review | `privacy-reviewer` (impl: `privacy-engineer`) |
| Store/platform/legal/licensing limits | `platform-policy-reviewer` |
| "Is this worth building vs. the competition" | `competitive-reality-checker` |
| Integration/evidence-based certification | `reality-checker` |
| Rust code structure | `rust-refactoring-specialist` |
| Diff review before merge | `code-reviewer` |
| Smallest-diff enforcement | `minimal-change-engineer` |
| Desktop/Tauri/packaging | `desktop-app-engineer` |
| Video encode/bitrate/latency | `video-streaming-engineer` |
| Perf measurement | `performance-benchmarker` |
| E2E/automation | `test-automation-engineer` |
| Docs/README/API text | `technical-writer` |
| Market intel, competitive/trend/pricing research | `competitive-intelligence-researcher` |

## 7. Skills map (load with `skill` — `skill: allow` is set in `opencode.json`)

Every agent file also carries a `## 🧰 Skills` section with its own role-appropriate triggers.
Summary:

| Agent(s) | Skills |
|---|---|
| `ui-designer` | `theme-factory`, `canvas-design`, `frontend-design`, `high-end-visual-design`, `minimalist-ui`, `industrial-brutalist-ui`, `apple-design`, `redesign-existing-projects` |
| `brand-guardian` | `brandkit`, `canvas-design`, `theme-factory`, `high-end-visual-design`, `frontend-design` |
| `ui-finish-gate-reviewer` | `break-ui`, `redesign-existing-projects`, `emil-design-eng` |
| `ux-researcher` | `research`, `deep-research`, `break-ui` |
| `ux-architect` | `codebase-design`, `domain-modeling`, `break-ui`, `mobile-native` |
| `persona-walkthrough-specialist` | `break-ui`, `mobile-native`, `animation-vocabulary` |
| `human-factors-specialist` | `apple-design`, `animation-vocabulary`, `animate`, `find-animation-opportunities` |
| `accessibility-specialist` | `break-ui`, `animation-vocabulary`, `apple-design` |
| `frontend-developer` | `frontend-design`, `theme-factory`, `canvas-design`, `shadcn`, `animate`, `emil-design-eng`, `mobile-native`, `imagegen-frontend-web` |
| `frontend-engineer` | `shadcn`, `frontend-design`, `animate`, `improve-animations`, `emil-design-eng`, `mobile-native` |
| `senior-developer` | `shadcn`, `frontend-design`, `animate`, `emil-design-eng`, `theme-factory` |
| `mobile-app-builder` | `mobile-native`, `animate-expo`, `write-swift`, `foundation-models-on-device` |
| `mobile-engineer` | `mobile-native`, `animate-expo`, `write-swift`, `foundation-models-on-device` |
| `desktop-app-engineer` | `ponytail`, `ponytail-review`, `codebase-design` |
| `rust-refactoring-specialist`, `minimal-change-engineer`, `code-reviewer` | `ponytail`, `ponytail-review`, `ponytail-audit`, `code-review`, `codebase-design` |
| `technical-architect` | `codebase-design`, `domain-modeling`, `ponytail`, `ponytail-review` |
| `software-architect` | `domain-modeling`, `codebase-design`, `ponytail` |
| `security-architect`, `security-reviewer`, `application-security-engineer` | `graft`, `diagnosing-bugs`, `domain-modeling` |
| `privacy-engineer`, `privacy-reviewer` | `graft`, `research`, `deep-research` |
| `platform-policy-reviewer`, `competitive-reality-checker`, `competitive-intelligence-researcher`, `product-strategist` | `deep-research`, `research` (+ `report` where noted) |
| `video-streaming-engineer` | `ponytail`, `diagnosing-bugs` |
| `performance-benchmarker` | `diagnosing-bugs`, `ponytail-gain` |
| `test-automation-engineer` | `tdd`, `break-ui`, `migrate-to-shoehorn` |
| `reality-checker` | `break-ui`, `ponytail-audit`, `ponytail-gain` |
| `technical-writer` | `writing-for-agents`, `full-output-enforcement`, `report` |

## 8. Invocation

- Spawned with the `subagent` tool, one task per agent; independent reviewers run in parallel.
- Slash commands: `/design-review`, `/finish-gate`, `/persona-walkthrough`, `/council`, `/reality-check`.
- Direct: "use the `security-reviewer` subagent to review the handshake".
- Agents return text; the primary session applies changes (advisory agents never edit).

## 9. Shared output envelope

```markdown
# <Agent Name> — <Review | Spec | Walkthrough>: <target>
**Verdict:** NEEDS WORK | PASS (gate agents) / see recommendation (council)
**Evidence reviewed:** <files, doc sections, screenshots/tests run>

## Findings
🔴 <blocker> — <file/doc ref> — <why it matters>
🟡 <suggestion> — <ref>
💭 <nit> — <ref>

## Recommendation
Keep / cut / redesign — <specific deltas>

## Handoffs
- → `<agent-id>`: <trigger>

### Reality Check
- What is actually feasible right now?
- What is risky, expensive, slow, or blocked?
- What assumptions are probably wrong?
- What should be cut, delayed, or simplified?
- What would I regret building first?
- Feasibility score: 1–10
- Recommendation: build now / defer / reject
```

## 10. Provenance

Agent personas in this system are adapted from [msitarzewski/agency-agents](https://github.com/msitarzewski/agency-agents)
(MIT License, © 2025 AgentLand Contributors) and personalized for OpenMirror: repo anchors
(`docs/PRD`, `docs/TRD`, `docs/App_Flow`, `AGENTS.md` non-negotiables), the 12-section structure
above, and the mandatory Reality Check block. Generic content that does not apply to this stack
(Laravel/PHP, SSR/SEO/Lighthouse/PWA) was removed. Each agent file names its base source in an
HTML comment directly after the frontmatter.
