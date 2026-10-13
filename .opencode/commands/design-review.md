---
description: Design review of a screen/flow - UI Designer + UX Architect + Brand Guardian, then UI Finish Gate
---
Run a design review of: $ARGUMENTS

1. Spawn in parallel (background): `ui-designer`, `ux-architect`, `brand-guardian`, each with the
   target, the applicable `docs/App_Flow` section, and `docs/Agent_Framework.md` §9 envelope.
2. Then spawn `ui-finish-gate-reviewer` with all three outputs (it defaults to NEEDS WORK).
3. Merge into ONE report: consolidated findings by severity with file/doc refs, the gate verdict,
   handoffs, and one Reality Check block. Do not edit files; I will approve fixes separately.
