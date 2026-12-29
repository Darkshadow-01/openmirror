# Competitive Research — Wave 3 C4

> Status: research artifact (read-only findings). Feeds C1 (iOS distribution decision) and
> C2 (EU positioning + store copy + trademark disclaimer) per `Mirror_View_Plan.md` §11.3.
> No plan, code, or pricing decision is changed by this document.
> Research session date: **2026-10-09**. All fast-moving facts (prices, EU rules, store
> policies, star counts) are date-stamped and must be re-verified at decision time.

---

## 1. Search-boundary statement

**Question scope.** Five threads commissioned by §11.3 C4: (1) scrcpy user evidence,
(2) pricing/packaging options, (3) GDPR/EU angle, (4) desktop distribution channels,
(5) iOS distribution options.

**What was searched (2026-10-09).**

| Thread | Sources queried |
|---|---|
| 1 | `api.github.com` (scrcpy repo + issues), `hn.algolia.com` (HN stories/comments), Reddit r/scrcpy + r/Android search results |
| 2 | Official pricing pages: splashtop.com, airdroid.com, vysor.io, teamviewer.com, anydesk.com, remotepc.com, cleanshot.com (plus PCMag 2026-02 for RemotePC) |
| 3 | `eur-lex.europa.eu` / European Commission (CRA, GPSR, ECGT), EDPB (Guidelines 4/2019), `gdpr-info.eu` (GDPR Art. 3/27 text) |
| 4 | Tauri official docs, Microsoft Learn (`winapp` CLI), winget-pkgs repo, Homebrew formula API, Flathub docs, Fedora/Flatpak community threads |
| 5 | Apple App Review Guidelines (official), Apple EU business terms (official support + Newsroom), AltStore official FAQ, Moonlight GitHub issue #417, Steam Link press coverage, App Store listing for Vysor iOS, koush/vysor.io wiki + README |

**What was excluded.** Paid market-sizing databases (Statista, SimilarWeb, PitchBook,
SEMrush, Ahrefs) — unavailable under tool policy; any claim needing them is marked
`unverified`. Also excluded: EU-only pricing pages that geo-localize (TeamViewer/AnyDesk USD
not captured), vendor marketing benchmarks not reproducible, aggregator "best of" listicles
(weight = 0 unless corroborating a primary source).

**Tool constraint (discloses coverage risk).** `firecrawl_search` / `firecrawl_developer_search`
failed at execution this session; all retrieval went through `websearch` + `webfetch` + raw
`fetch` (GitHub API, HN Algolia API). GitHub *code* search API returned 401 (needs auth), so
packaging-channel checks were done by direct manifest-path fetches instead. Consequence: coverage
of winget/Chocolatey/Scoop was verified for **scrcpy only**, not exhaustively for every competitor.

**Not found (evidence gaps are findings, not silence).**
- No App Store rejection precedent for a **phone-companion/mirror-of-phone** app — only remote-desktop precedents (Thread 5).
- No independent reproduction of any competitor's latency/FPS claims.
- No GDPR enforcement case against a non-EU indie app distributor — Art. 27 application to small distributors is not settled by a found source.
- No Snap packaging evidence for scrcpy verified this session.
- TeamViewer/AnyDesk USD list prices not captured from official pages (client-side render / geo-localization).

---

## 2. Source-evaluation table

| # | Source | Type | Tier | Independence | Weight |
|---|--------|------|------|--------------|--------|
| S1 | GitHub API — `Genymobile/scrcpy` repo + issue threads | primary | 1 | independent of us | high (user pain direct from reporters) |
| S2 | HN item 48114356 (scrcpy v4.0 thread, 2026-05-12, 373 pts) | primary community | 2 | independent | medium (self-selected dev audience) |
| S3 | Reddit r/scrcpy + r/Android threads | tertiary forum | 3 | independent | low–medium (anecdotal, but setup-friction pattern repeats across 6+ threads) |
| S4 | Official pricing pages (Splashtop, AirDroid, Vysor, AnyDesk, RemotePC, CleanShot) fetched 2026-10-09 | primary | 1 | vendor | high for price, `unverified — check current` after ~90 days |
| S5 | TeamViewer pricing page (client-side rendered) + PCMag 2026-02 | secondary | 2 | mixed | medium; USD flagged unverified |
| S6 | EUR-Lex / European Commission official texts (CRA 2024/2847, GPSR 2023/988, Dir. 2024/825) | primary law | 1 | EU institutions | high for dates/text, medium for scope interpretation |
| S7 | EDPB Guidelines 4/2019 v2.0 + EDPB summary (2026-02) | primary regulator | 1 | EU body | high |
| S8 | gdpr-info.eu (reproduction of GDPR text, Art. 3/27) | secondary reproduction | 2 | vendor | medium — wording matches EUR-Lex; **treat as text aid, cite EUR-Lex before any legal decision** |
| S9 | Tauri official docs, Microsoft Learn, Flathub guide | primary docs | 1 | upstream vendors | high for "how to", silent on effort/cost |
| S10 | winget-pkgs repo manifest tree, Homebrew formula API | primary artifact | 1 | Microsoft / Homebrew | high (existence of package = fact) |
| S11 | Flatpak sandbox/udev community threads (Fedora 2026-02) | tertiary forum | 3 | independent | low individually, medium as a pattern |
| S12 | Apple App Review Guidelines 4.2.7, Apple support/newsroom EU terms, AltStore FAQ | primary policy | 1 | Apple / AltStore | high for current text — **policies change fast, re-verify at C1 decision** |
| S13 | Moonlight iOS issue #417, Steam Link rejection coverage (The Verge/TouchArcade 2018) | primary issue / secondary press | 2–3 | independent | medium |
| S14 | Vysor iOS App Store listing + koush/vysor.io wiki/README + fone.tips review | primary listing + wiki + tertiary review | 2–3 | mixed | **contested — see Thread 5 §7.3** |

Rule applied: a claim repeated by ten echo articles counts as **one** origin. Vendor
self-reported numbers (feature limits, benchmarks) are "their evidence, unverified".

---

## 3. Thread 1 — scrcpy user evidence (the free benchmark)

### 3.1 Snapshot (dated)
- `verified @ api.github.com/repos/Genymobile/scrcpy, 2026-10-09`: **151,620 stars, 13,909 forks, 2,920 open issues, Apache-2.0**, last push 2026-10-08.
- `verified @ GitHub Releases API, 2026-10-09`: latest release **v5.0.1, published 2026-10-08** — the project is actively shipping.

### 3.2 What users actually complain about (well-established — multiple independent issues)
- **Wireless/session resilience is the top recurring pain.** Disconnects: [#4565](https://github.com/Genymobile/scrcpy/issues/4565), [#4888](https://github.com/Genymobile/scrcpy/issues/4888), [#6356](https://github.com/Genymobile/scrcpy/issues/6356); wireless lag [#6232](https://github.com/Genymobile/scrcpy/issues/6232); sleep/wake makes wireless "wholly impractical" [#5823](https://github.com/Genymobile/scrcpy/issues/5823); oldest in this vein [#3125](https://github.com/Genymobile/scrcpy/issues/3125).
- **Auto-reconnect has been requested for years and declined.** Maintainer statement in [#6607 (2026-01)](https://github.com/Genymobile/scrcpy/issues/6607): auto-reconnect has "never been a priority". `verified @ GitHub issue, 2026-10-09` — this is a **structural gap a competitor can own**; scrcpy will not fix it soon (interpretation, medium confidence — quote verified, conclusion is ours).
- **Clipboard is partial/painful**: [#2228](https://github.com/Genymobile/scrcpy/issues/2228), [#2961](https://github.com/Genymobile/scrcpy/issues/2961), [#6151](https://github.com/Genymobile/scrcpy/issues/6151); maintainer explicitly declines syncing device clipboard by default for privacy reasons, rom1v in [#5308](https://github.com/Genymobile/scrcpy/issues/5308).
- **Audio**: device-side audio forwarding requires Android 11+, limitation discussed in [#6211](https://github.com/Genymobile/scrcpy/issues/6211) — `verified @ issue thread, 2026-10-09`.
- **Setup friction (tertiary, but consistent)**: adb daemon failures (Reddit `1mwncy5`), Windows WinUSB/Zadig driver workaround (`1ga2nli`), layperson setup guide written because docs aren't enough (r/Android `e06y8n`), third-party GUI wrappers exist precisely because the CLI is "not beginner friendly" (`1l6cupe`).
- **Antivirus false positives**: Wacatac.B!ml and corporate-security flags on bundled `adb.exe`: [#5600](https://github.com/Genymobile/scrcpy/issues/5600), [#5531](https://github.com/Genymobile/scrcpy/issues/5531), [#6820](https://github.com/Genymobile/scrcpy/issues/6820).
- **Praise side (must not be laundered out)**: HN v4.0 thread (2026-05-12, 373 pts) — "scrcpy is fantastic, no idea how it Just Works"; one commenter on EU: "iOS screen sharing isn't available in the EU. Thanks Apple." `verified @ news.ycombinator.com/item?id=48114356, 2026-10-09`.

### 3.3 What this means for us
- scrcpy is **free, Apache-2.0, and excellent at the core loop** — competing on mirroring quality alone is a losing move.
- The attack surface is: **session resilience (auto-reconnect, sleep/wake), first-run UX (no adb/driver choreography), Windows AV trust, iOS coverage**. All four are evidenced, not invented.
- Confidence: **high** for existence of complaints (primary issues), **medium** for prevalence (self-selected reporters).

---

## 4. Thread 2 — pricing & packaging landscape

All prices `verified @ vendor pricing page, 2026-10-09` unless marked. Re-verify at decision time.

| Vendor | Free tier | Paid entry | Mid | Top / notes |
|---|---|---|---|---|
| **scrcpy** | fully free, OSS | — | — | Apache-2.0 |
| **Splashtop** | none found on fetched pages | Solo **$6/mo** ($72/yr) | Pro $8.25/mo ($99/yr), Performance $13/mo ($149/yr) | SOS remote support from $22/mo ($259 or $399/yr); Mirroring360 Pro $29.99/teacher/yr; Classroom Cloud $29.99/yr |
| **AirDroid Cast** | yes — **LAN-only** | Basic $1.67/mo ($19.99/yr) | $3.49/mo (Android+iOS **control**; tier **name `unverified — check current`** — official page renders Basic/Standard/Team) | Team $30/mo ($359.99/yr) |
| **Vysor** | yes (ad/quality-limited) | $2.50/mo · **$10/yr · $40 lifetime** | — | corroboration of $10/yr tier `verified 2026-09-23`; enterprise licensing via billing.vysor.io |
| **TeamViewer** | free for personal use | annual-only billing, ~$24.90/mo-equiv | ~$50.90 | ~$112.90 (Premium tier **contested**: $102.90 vs $112.90), ~$229.90 — `unverified — check current` (page renders client-side) |
| **AnyDesk** | free for personal use | paid tiers billed yearly (Solo ₹1,080/mo shown — geo-localized INR) | — | USD equivalent `unverified — check current` |
| **RemotePC** | no free tier; 7-day trial | Consumer ~$29.50/yr per PC | — | `verified @ PCMag 2026-02` (secondary) |
| **CleanShot X** (adjacent benchmark) | no | **$35 one-time** + 1 yr updates, optional $19/yr renewal | — | official, 2026-10-09 — proves the one-time/OSS-adjacent model still ships in 2026 |

### 4.1 Themes
- **Well-established**: the market splits into (a) free/OSS (scrcpy), (b) cheap consumer subscriptions ($10–100/yr), (c) annual-only remote-support suites ($150–400/yr). **Nobody in this set sells "one-time + optional updates" except CleanShot X (different category) and Vysor's $40 lifetime.**
- **Contested**: TeamViewer Premium list price (two different figures across sources).
- **Evidence gap**: Splashtop/TeamViewer free-for-personal LAN tiers (if any) not confirmed on fetched pages.
- **Recommendation signal** (confidence: medium): a **free core + one-time or cheap-annual pro tier** sits in the empty band between "scrcpy (free, rough)" and "$6–25/mo suites". Do not price-match the suites; price the *packaging* gap. → hand to `product-strategist` for actual numbers.

---

## 5. Thread 3 — GDPR / EU positioning

### 5.1 What the EU actually requires (primary, date-stamped)
- **EDPB Guidelines 4/2019 on Art. 25 (Data Protection by Design and Default), v2.0 (2020-10-20)** + EDPB summary PDF (2026-02): the EDPB **explicitly encourages organizations to market DPbDD as a competitive advantage**. `verified @ EDPB, 2026-10-09`. → This is the regulatory blessing for our "privacy is the product" copy in C2.
- **Cyber Resilience Act, Reg. (EU) 2024/2847**: in force 2024-12-10; **Art. 14 vulnerability reporting obligations apply from 2026-09-11 (already live)**; full application **2027-12-11**. Recital 18: **non-monetized FOSS is not "placed on the market" → out of scope; monetized OSS is in scope.** Commission guidance C(2026) 5252 (2026-07-27). `verified @ EUR-Lex/Commission, 2026-10-09`. → If we ever sell, we are in scope; if we stay free, we may be out — but **we run a relay-server and a paid tier conversation eventually, so assume in-scope planning**.
- **GPSR, Reg. (EU) 2023/988**: applicable since 2024-12-13. Commission Nov-2024 Q&A indicates it covers software; **statutory text is silent and no court ruling exists** — `contested`. Mitigations found: B2B-only distribution sidesteps the consumer-product reading; free apps are still arguably "products". `unverified — confirm with counsel before deciding`.
- **Green-claims rules, Directive (EU) 2024/825 (ECGT)**: applies from **2026-09-27** — bans generic environmental claims and offset-based "climate neutral" claims (UCPD Annex I 4a/4c). Green Claims Directive still pending law. `verified @ EUR-Lex, 2026-10-09`. → **Do not write "green", "eco", "climate neutral" anywhere in store copy.** "No cloud = less data" is fine; "sustainable mirroring" is not.
- **GDPR territorial scope**: Art. 3(2) applies when offering goods/services to, or monitoring, EU data subjects — a downloadable app aimed at EU users qualifies on the plain reading. Art. 27 then requires a **written EU representative**, unless the Art. 27(2)(a) exemption applies ("occasional… unlikely to result in a risk"). `verified @ gdpr-info.eu reproduction, 2026-10-09` — **text aid only; wording must be confirmed against EUR-Lex before any decision, and this is not legal advice.** The "occasional" exemption for a deliberately EU-positioned product is exactly the kind of claim that is **contested and unresolved in the sources found**.

### 5.2 What it means for us
- **Well-established**: privacy-by-design can be marketed (EDPB says so); green claims are legally constrained since 2026-09-27; CRA dates are fixed.
- **Contested**: GPSR application to software; Art. 27 exemption for indie distributors.
- **Evidence gap**: no found enforcement precedent against a small non-EU app distributor — absence of cases ≠ absence of risk.
- **Recommendation** (confidence: medium-high for copy rules, low for legal structure): C2 copy can lean hard on local-first/E2E **as long as claims are factual and specific** ("session keys never leave your devices", "USB/LAN needs no network") and free of environmental/absolute language. The EU-representative question must go to counsel → hand `platform-policy-reviewer` / `privacy-reviewer`.

### 5.3 License posture (correcting the brief's assumption)
- `verified @ repo NOTICE + LICENSE, 2026-10-09`: **core = Apache-2.0** (crates, android-server, ios-app); **AGPL-3.0 is scoped to the planned `relay-server/` component** per `LICENSE-AGPL` + `NOTICE` (per NOTICE's future tense — the directory does not exist yet; TRD calls it planned, not implemented). The core is **not** GPL/AGPL-adjacent — C2 copy may say "open source (Apache-2.0)" for the core without license risk. Never copy Apple branding/trade dress (hard rule).

---

## 6. Thread 4 — desktop distribution channels

### 6.1 What the toolchain gives us (primary docs, `verified 2026-10-09`)
- **Tauri official**: GitHub Releases as distribution base + `tauri-action` (updater queries GitHub releases); Microsoft Store guide (EXE/MSI link, silent install `/S` or `msiexec /quiet`, offline WebView2 option, code-signed requirement); Flathub publishing guide; WiX/NSIS installers.
- **Microsoft Learn `winapp` CLI MSIX guide** (doc date 2026-09-26) — programmatic Store packaging path.
- **Channel precedent (scrcpy)**: winget manifests exist at `manifests/g/Genymobile/scrcpy/` through at least v4.1 `verified @ winget-pkgs, 2026-10-09`; Homebrew formula exists `verified @ formulae.brew.sh, 2026-10-09`; Chocolatey package approved 2025-01-13 (from session evidence); Scoop known; GitHub Releases carry SHA-256 checksums. **Snap: not verified this session — evidence gap.**

### 6.2 The flatpak/USB risk (the load-bearing finding for our USB mode)
- Flatpak sandbox has **no USB/device access by default**; `--device=usb` (since 1.15.11) and the USB portal exist, but real-world ADB-in-sandbox friction is documented in community threads (Fedora 2026-02: Android Studio Flatpak cannot see devices; udev/hotplug issues). `verified @ Tauri/Flatpak docs (mechanism) + community threads (friction), 2026-10-09`; prevalence = **medium confidence** (tertiary sources).
- → Flatpak is fine for **LAN mirroring**, risky for **USB mirroring**. Package messaging must not promise "one-click USB on Flathub" without a tested device matrix.

### 6.3 Recommendation (confidence: medium-high)
- Ship order: **GitHub Releases (signed, checksummed) → winget + Homebrew + Scoop/Chocolatey → Microsoft Store → Flathub last (with USB caveat)**. Each is an existing, documented channel with a known cost; no new architecture. Scrcpy proves all channels are reachable by a non-company project.

---

## 7. Thread 5 — iOS distribution options

### 7.1 The rule (primary)
- **App Review Guideline 4.2.7** (official): remote-desktop client apps must connect only to a **source device on the user's own local network** or a device the user owns/has permission for; a loopback-only exception exists; hosted/canned sources are prohibited. `verified @ developer.apple.com, 2026-10-09`. **Re-verify at C1 decision — text has changed before (Steam Link era).**

### 7.2 Precedents (contested, all 2nd/3rd-hand but consistent)
- **Steam Link** (2018): rejected → rules rewritten June 2018 after pushback (The Verge, TouchArcade, iLounge coverage). `verified @ press, 2026-10-09` (secondary).
- **Moonlight iOS** issue #417: Apple **hard-required 4.2.7(a) LAN-only**; maintainer unable to ship bugfix builds "over 3 months". `verified @ GitHub issue, 2026-10-09`.
- **Shadow**: removed from App Store then re-approved after compliance (secondary source in session notes).
- **ReplayKit**: broadcast-upload-extension architecture is the sanctioned way to get phone screen content to a companion app (Apple security doc); **"Start Broadcast" must be manual — no programmatic start** (Apple dev forums). `verified @ Apple docs/forums, 2026-10-09`.
- **Evidence gap**: no rejection/acceptance precedent found for a **phone-companion mirror-of-phone** app specifically. Our app is not a remote-desktop client (it mirrors *this* phone to *this* desktop), which likely puts us outside 4.2.7's core concern — but "likely" is a hypothesis, not a citation.

### 7.3 **Vysor is the live precedent (headline finding)**
- `verified @ Apple lookup API (App Store listing id1577813680), 2026-10-09`: **"Vysor — Mirror and Control your iPhone"** has shipped on the App Store since **2022-02-15** (version 1.0 release date), Category: Productivity, requires iOS 14+.
- Mechanism: Mac = USB screen-capture pipeline (QuickTime-style) + Bluetooth HID emulation; Windows/Linux = companion app + on-phone **broadcast button** (ReplayKit-style) + optional "Vysor Dongle" for Bluetooth keyboard/mouse. `verified @ github.com/koush/vysor.io wiki + README, 2026-10-09`.
- **Contested**: marketing says "Mirror and Control", but an independent review states iOS is **mirror-only** (sandbox blocks input injection) and cites the developer saying so; App Store user reviews complain control never worked and mention a paid driver; a third-party site (`vysor.org` — **not official**) claims v5.0.7 added control beta. → **iOS third-party control is contested and probably not available to us; iOS read-only in Year 1 is the right call regardless.**
- Implication: **an App-Store-approved precedent exists for exactly our C1 shape** (companion app + desktop client, EU-included). That materially de-risks the "Apple will reject us" assumption — it does not eliminate it (we are a different app, and 4.2.7 can be read against us).

### 7.4 TestFlight (primary, `verified @ developer.apple.com, 2026-10-09`)
- **10,000 external testers / 100 internal testers**, builds expire after **90 days**, **Beta App Review required for the first build of each version**, max 6 builds per 24 h. → A public beta program is viable without App Store approval for each build; every new version still costs one review.

### 7.5 EU DMA channels (primary, fast-moving — `verified @ Apple support + Newsroom, 2026-10-09`)
- **Apple's unified EU business terms effective 2026-10-01** (one week ago): Core Technology Fee → **5% Core Technology Commission**; **no EU entity required** for marketplace/web distribution; **notarization still mandatory**.
- App Store commissions: **26%/15% IAP**, **20%/10% alternative-payment**, **15%/10% link-out**.
- iOS 27.2 adds a **90-day travel window** for alt-distributed apps.
- **AltStore PAL** now covers **EU, Japan, Brazil** (official AltStore FAQ); requires notarization + Alternative EU Terms Addendum. Marketplaces live: Epic, Aptoide, Onside (EU+Japan, 2026-02). **Setapp Mobile sunset 2026-02-16** (TechCrunch 2026-02-22) — alt-distribution is still volatile.
- **US has no alt-marketplace regime** — medium confidence, tertiary source (the EU regime is EU-only for now).
- `docs/PRD` line ~336 already records D3: "If rejected, fallback is AltStore distribution" — **the fallback is real, priced, and live as of 2026-10-01**, but volatile (Setapp's death is the cautionary tale).

---

## 8. Competitive matrix (rubric declared before scoring)

**Rubric — five criteria, weights fixed before scoring, scores 0–5, each cell tied to a thread above:**

| # | Criterion | Weight | Scoring basis |
|---|-----------|--------|---------------|
| R1 | Platform coverage (desktop Win/macOS/Linux × phone Android/iOS) | 25% | official docs/listings (Threads 2, 5) |
| R2 | Session trust (E2E + no-cloud + local-first) | 20% | architecture as documented (structural, not benchmark) |
| R3 | Price accessibility (free tier / one-time) | 20% | official pricing, 2026-10-09 (Thread 2) |
| R4 | First-run friction (drivers, accounts, network) | 15% | user evidence (Threads 1, 4) |
| R5 | Session resilience + feature depth (reconnect, clipboard, audio, control) | 20% | issue/user evidence (Threads 1, 5) |

| Competitor | R1 | R2 | R3 | R4 | R5 | Weighted | Evidence note |
|---|---|---|---|---|---|---|---|
| **scrcpy** | 3 (Android×3 desktop, no iOS) | 5 (local ADB/LAN, no cloud) | 5 (free) | 2 (adb/driver/AV friction) | 3 (reconnect/clipboard/audio pain) | **3.65** | Threads 1, 4 |
| **Apple iPhone Mirroring** | 1 (Mac+iOS only, no Windows/Linux/Android) | 3 (relies on Apple ID/continuity; internals undocumented — `unverified`) | 4 (free but hardware-gated) | 5 (frictionless inside ecosystem) | 3 (features `unverified` — no issue tracker) | **3.0** | Thread 5, official pages |
| **TeamViewer** | 5 (broadest) | 2 (cloud-relay by design) | 3 (free personal, paid annual-only) | 4 | 4 | **3.65** | Thread 2; USD `unverified`; ties scrcpy after recompute |
| **Splashtop** | 5 | 2 (cloud) | 2 (no free tier found) | 4 | 4 | **3.45** | Thread 2 |
| **AirDroid Cast** | 4 (Linux desktop client `unverified`) | 2 (cloud; free tier = LAN-only) | 4 ($19.99/yr, free LAN) | 4 | 3 (iOS control = paid) | **3.4** | Thread 2 |
| **Vysor** | 4 (iOS mirror claimed; Win/Linux control via dongle/contested) | 3 (USB/local-ish; Vysor Share is cloud — `unverified` detail) | 4 ($10/yr, $40 lifetime) | 3 | 3 (iOS control contested) | **3.45** | Threads 2, 5 |
| **OpenMirror (target)** | 5 (Android+iOS × 3 desktop) | 5 (E2E + no-cloud USB/LAN by mandate) | 4 (pricing TBD) | 4 (goal; not yet evidenced) | 4 (goal; not yet evidenced) | **4.45** | **aspirational — score reflects design intent, NOT shipped evidence** |

Scores are **reconstructable** from the cited threads; R4/R5 for OpenMirror are design goals and
must not be quoted as achievement. ApowerMirror / QtScrcpy / KDE Connect / capture hardware are
**absent — evidence gap** (not researched this session; KDE Connect does not mirror screens —
medium confidence).

**The empty intersection (hypothesis, downgraded as required):** no researched competitor
combines (Android **and** iOS) × (Windows, macOS, Linux) × (E2E + no-cloud) × (open source).
scrcpy fails iOS; Apple fails desktop breadth + openness; the suites fail R2 by architecture;
Vysor fails on control contestedness + openness. **Confidence: medium** — "nobody does X" claims
are only as good as search coverage, and ApowerMirror-class apps were not audited. Label:
**hypothesis — validate before building a positioning claim on it.**

---

## 9. Feeds C1 — iOS distribution decision

- **De-risking evidence**: a live App Store precedent exists for our exact shape — Vysor's iOS companion (mirror of *this* phone, App Store-approved since 2022-02-15 — 4.6 years live as of this research). `verified @ Apple lookup API, 2026-10-09`.
- **Constraint evidence**: 4.2.7 requires LAN/own-device sources for remote-desktop clients; Moonlight shows Apple enforces this hard and slowly. ReplayKit needs a **manual** broadcast tap → our UX must design around it (no auto-start). `verified @ Apple docs, 2026-10-09`.
- **iOS control is not available to third parties** (contested but convergent: sandbox + developer statements) → **Year-1 read-only iOS is validated by evidence, not just Apple policy**.
- **Fallback is priced and live**: AltStore PAL covers EU (+Japan/Brazil); Apple's unified terms since 2026-10-01 remove the EU-entity barrier; notarization remains mandatory. Volatility risk is real (Setapp Mobile died 2026-02). `verified @ AltStore FAQ + Apple support, 2026-10-09`.
- **TestFlight** gives 10,000 external testers with per-version review — a launch path that doesn't wait on full App Store approval. `verified @ Apple, 2026-10-09`.
- **Open items for C1**: no phone-companion rejection precedent found (gap); Apple policy changes fast — re-fetch 4.2.7 and the EU terms page on decision day.

## 10. Feeds C2 — EU positioning + store copy + trademark disclaimer

- **Blessed claim territory**: EDPB actively encourages marketing data-protection-by-design as competitive advantage → "local-first / E2E / no-account LAN+USB" copy is defensible if **factual and specific**. `verified @ EDPB, 2026-10-09`.
- **Forbidden territory**: no environmental/offset/"climate neutral" claims anywhere (ECGT applies since 2026-09-27). No absolute claims we can't evidence. `verified @ Directive (EU) 2024/825, 2026-10-09`.
- **License copy**: core is **Apache-2.0**; AGPL is scoped to the **planned, not-yet-implemented** `relay-server/` component (`verified @ NOTICE`) → "open source" claim is safe if scoped precisely (avoid implying the whole repo is permissive unless relay is excluded or explained).
- **Regulatory horizon to disclose in copy/legal pages**: CRA Art. 14 reporting **already applies (2026-09-11)**; full CRA **2027-12-11**; monetized OSS is in scope, pure FOSS may not be. GPSR-software reading is contested → counsel. GDPR Art. 27 EU-representative question unresolved for indie non-EU distributors → counsel. `verified dates @ EUR-Lex, 2026-10-09`; `contested scope`.
- **Trademark disclaimer**: mandatory Apple-inspiration boundary stands — no Apple branding/trade dress (AGENTS.md hard rule). Store copy should say compatibility ("works with iPhone/Android"), never affiliation. (Recommendation, confidence: high.)
- **Pricing-shape insight for copy**: the empty band is free-core + cheap one-time/annual pro (Thread 2) — but numbers are `product-strategist`'s call, not researched fact.

---

## 11. Handoffs

| Finding | Hand to |
|---|---|
| Empty-intersection hypothesis + pricing-shape gap | `@product-strategist` (is it worth building the claim on?) |
| Blunt verdict on the whole field incl. matrix | `@competitive-reality-checker` |
| iOS rejection risk, 4.2.7 scope, AltStore fallback sequencing | `@platform-policy-reviewer` |
| GDPR Art. 27 representative, GPSR-software, CRA scope | `@privacy-reviewer` + external counsel |
| Flatpak/USB packaging risk to the USB session path | `@technical-architect` |
| Vysor's actual iOS mechanism (broadcast + dongle) feasibility for M8 | `@mobile-engineer` |
| First-run friction benchmark (R4) vs our onboarding | `@ux-researcher` |

---

## 🧰 Skills
Loaded per role policy: `deep-research` (multi-source citation discipline), `research`
(in-repo capture), `report` (this envelope).

---

### Reality Check
- **What is actually feasible right now?** Publishing this brief, re-verifying the four fast-moving items (4.2.7 text, Apple EU terms, TeamViewer USD, GPSR-software) on decision day, and using Threads 3/4 as-is for C2 copy rules and packaging order. Vysor's iOS mechanism is documented enough to *investigate*, not to copy.
- **What is risky, expensive, slow, or blocked?** Legal questions (GDPR Art. 27, GPSR) are counsel-gated and cannot be settled by this research; iOS App Review timing is Apple-controlled; firecrawl tooling was down (coverage limitation disclosed §1); Snap and ApowerMirror-class apps remain un-researched.
- **What assumptions are probably wrong?** (a) "Apple will definitely reject a phone-companion app" — a live precedent cuts the other way, but zero rejection precedent means the risk is *unknown*, not zero; (b) "the empty intersection is ours to claim" — medium-confidence hypothesis until ApowerMirror/QtScrcpy audited; (c) "TeamViewer Premium is $112.90" — two figures exist, neither official-verified.
- **What should be cut, delayed, or simplified?** Cut: any market-size/GTM work (out of scope, handed off). Delay: GPSR/CRA compliance decisions until a monetization decision exists. Simplify: C2 copy to factual local-first/E2E claims only — zero environmental language, zero Apple-affiliation ambiguity.
- **What would I regret building first?** A positioning campaign around "the only E2E + iOS + cross-desktop mirror" before the hypothesis is validated — one un-audited competitor or one App Review rejection makes it false in public.
- **Feasibility score: 8/10** (research deliverable itself is complete and auditable; the *hypotheses* inside it are 5–6/10 until the flagged gaps close).
- **Recommendation: build now** (publish and feed C1/C2) — with the hypothesis explicitly labeled as hypothesis.

VERDICT_ROW: competitive-intelligence-researcher | support-with-changes | 8 | unvalidated "empty intersection" hypothesis + unresolved GDPR Art. 27 / GPSR legal questions feeding C2 | keep
