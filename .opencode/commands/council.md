---
description: Blunt feasibility review by the domain expert council (scores 1-10)
---
Convene a domain expert council on: $ARGUMENTS

Spawn in parallel (background): `product-strategist`, `technical-architect`, and every other council
agent relevant to the topic (use `docs/Agent_Framework.md` §6 handoff matrix to choose; include
`security-reviewer`, `privacy-reviewer`, and `platform-policy-reviewer` whenever the topic touches
session paths, data, or distribution). Each returns the §9 envelope with a 1-10 feasibility score.

Then produce a verdict table (agent | verdict | score | top risk | cut/keep/redesign) plus a
synthesis: conflicts between experts are reported, not smoothed over; the recommendation is the
lowest defensible score's action (build now / defer / reject).
