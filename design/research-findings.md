# UX Research Findings — Single-Surface Redesign (floating mirror + 4 options)

**Agent:** `@ux-researcher` · **Date:** 2026-10-10 · **Status:** complete, handed to implementation
**Research basis:** `no primary research available — inference from PRD only`. Every finding is labeled **Observed** (doc/code/screenshot evidence) or **Inferred** (`unverified`).
**Evidence reviewed:** `docs/PRD` (full — §1.3 personas A–E, §1.4 pain points, §1.5 F1–F7, §1.6 US-001–020, §1.9, §1.10, §1.11); `docs/App_Flow` (full — §3.1 journeys, §3.2 nav map, §3.3 Screens 1–5, §3.4 rules, §3.5 states); `docs/screenshots/mirror-view.png`; `docs/Mirror_View_Plan.md` (U2/U4, §11.3 cuts); `docs/Build Progress.md` (Wave 3 C3 clipboard); `docs/Privacy_Policy.md`; `docs/Backend_Schema`; `docs/compatibility.md` numbers (via Build Progress).

**Approved direction under validation:** Dashboard, Sessions, Devices, and Settings screens and navigation are removed. ONE surface: floating mirrored-device screen + exactly 4 options — **Connect, Screenshot, Clipboard, Settings (modal sheet)**. Recording cut. Feel target: Apple iPhone Mirroring. Latency target: ~40ms full-chain.

**Score context:** feasibility **7/10 — build now** for the UX redesign itself (mostly removal/relocation of existing, documented capability: device-frame F4.9 ships, auto-hide toolbar, snapshot, one-shot clipboard, full Settings sections all exist). The **~40ms latency target alone is 5/10**: measured host leg is gpu_convert P50 15.763ms + rgba_base64 6.498ms ≈ **22.3ms before any device leg**, vs a ≤15ms USB total budget (`docs/compatibility.md`) — a documented top optimization candidate, not a shipped reality. The UX must stay honest (latency chip) while that lands.

---

## 1. Persona A–E validation results

| Persona | Core job (PRD §1.3) | Option serving it | Verdict |
|---|---|---|---|
| **A — Alex, Mobile Dev (Primary)** | Plug in → mirror → type without picking up phone (US-001 P0, US-002 P0) | **Connect** (first-run + multi-device switching); control is direct on the surface, not an option | ✅ Served |
| **B — QA / Automation (Primary)** | Scriptable headless pipeline (US-006 P0, US-007 P0) | **None of the 4 — by design.** Her job lives in CLI/gRPC (F6.1–F6.6), never in the GUI | ⚠️ **GUI does not serve her primary job, and that is correct** as long as CLI/gRPC (F6) is untouched by this redesign. GUI still owes her US-008 (key fingerprint, P1) → Settings → Security |
| **C — Marcus, IT Support (Secondary)** | See employee device screen on corporate LAN (US-011 P1, US-012 P0) | **Connect** (diagnosis session); **Settings** → session history (pain point "No session audit logs" §1.4, affects B+C) | ✅ Served *iff* the Settings sheet keeps Security/Privacy history |
| **D — Yuki, Creator (Secondary)** | Record iOS/Android walkthroughs (US-014 P0, US-015 P0, US-016 **P2**) | **Screenshot** + OBS window capture (Mirror_View_Plan U4; F4.10 frame-purity makes the mirror OBS-capturable) | ⚠️ P0 stories (mirror, native aspect ratio) served. In-app **recording cut** removes US-016 (P2) — acceptable only via the OBS path; requires PRD sync (§6 below) |
| **E — Priya, Privacy (Tertiary)** | Verifiable encryption, zero-LAN-leak, telemetry opt-in (US-018/019/020) | **Settings only** — fingerprint (F3.5/F4.8), trusted-device revoke, retention, telemetry opt-in (§3.2 `/settings/about`) | ✅ Served *iff* the Settings **modal sheet is the FULL Settings** (General, Devices, Security, Privacy, Network, About — §3.3 Screen 4) |

**Blunt summary:** No primary persona is stranded **if the Settings sheet stays full** (truncate it and E and C become unserved). Persona B is CLI-only by design — acceptable *only* while F6/gRPC remains untouched. The two ways to strand A are: Connect as "reconnect last device" instead of a discovery/picker panel (F4.2, F5.1 need a home after dashboard removal), and losing the Android nav controls (see blocker 🔴-1).

---

## 2. The two 🔴 blockers and their resolutions

### 🔴-1 Session-control toolbar had no destination in the 4-option model
**Finding (Observed):** `App_Flow §3.3 Screen 3` toolbar ships 12 controls (nav Back/Home/Recents, mute/volume, rotation, scale, window size, screenshot, record, security, disconnect). The 4 options absorb only 2 (screenshot→Screenshot, record→cut). Android **Back/Recents have no keyboard binding** (only bare `Home` = keycode 3, §3.3 Input behavior) — so Persona A's control loop (US-002, F1.3) and the §3.1 Android journey ("control active") dead-ended.

**Resolution — toolbar replacement map → session menu:** all session-scoped controls map into a single **session menu**, surfaced from the auto-hide hover strip on the mirror (existing behavior: toolbar auto-hides after 3s, reappears on mouse move — §3.3 Screen 3). The session menu carries: Android nav cluster (Back/Home/Recents), rotation, scale cycle (Fit/Native/Integer — F4.4), window-size presets, security/fingerprint (live session), and disconnect (confirm dialog). The 4 top-level options remain Connect · Screenshot · Clipboard · Settings and are never displaced. In-frame error overlays (reconnect, paused, companion-paused) stay where they are — they are state, not controls.

### 🔴-2 First-run / pre-connect empty state was homeless
**Finding (Observed):** both §3.1 journeys start "Launch app → Welcome screen (no device connected)". The only documented empty state lived on the removed dashboard (`§3.3 Screen 2` states table: "Plug in a device" + "Enable WiFi discovery", ADB-guide link L116, iTunes/AMDS prompt L117). Without it, both journeys dead-end at step 1–3 for Persona A (US-001 P0) and the iOS §3.1 journey.

**Resolution — pre-connect empty state:** the single surface owns a designed **pre-connect empty state** (ported from the Screen 2 states table) showing: "Plug in a device" primary CTA, "Enable WiFi discovery" secondary, setup paths (**Set up Android** / **Set up iPhone** → iOS Setup Guide, §3.3 Screen 5), and connection-failure/retry (§3.5 Error state re-homed here and into the Connect flow). Onboarding (§3.2 `/onboarding`, Screen 1) remains the first-launch entry; skipping it lands on this empty state, not a blank frame. Deep link `openmirror://device/<serial>` (§3.4) opens the surface directly and auto-connects.

---

## 3. Honesty rules (capability truth — non-negotiable for implementation)

1. **No battery chip.** No battery capability exists anywhere in PRD, App_Flow, Backend_Schema, or code docs (repo-wide grep: "battery" appears only as bench power-state logging in `crates/*/benches/latency.rs`). A battery indicator = invented capability. ❌
2. **No notification-access / notification-forwarding chip.** Notification forwarding is an **explicit Year-2 cut** (Mirror_View_Plan §11.3). The "In use by &lt;name&gt;" line is *phone-side* (PRD F3.7), not desktop UI. ❌
3. **Clipboard = one-shot desktop→phone send, no history, ever.** Content is never stored (Privacy_Policy: "never stored on this computer"; Backend_Schema `text_value`: "NEVER written (zero writers)"). Phone→desktop direction is platform-BLOCKED on Android 10+ (Build Progress C3). UI must not imply a clipboard strip/history — label and copy say *send*, not *manage*. iOS = honest-disabled with "iPhone mirroring is view-only" (§3.3 Screen 3 input behavior); paused = "Session paused".
4. **Screenshot + Clipboard are honest-disabled pre-connect** with visible reasons (stable layout — never hidden). Connect and Settings stay enabled always.
5. **Latency chip stays** (US-004; amber >100ms + "High latency — check your network" tooltip, §3.3 edge cases). It is the only telemetry-like chip permitted — and it is local display, not telemetry (F7.2).
6. **iOS read-only badge is a requirement, not chrome** (F2.4 "Clear read-only mode indicator in UI") — always visible while connected, never auto-hidden.
7. **No new features beyond the approved set.** Everything else must re-home to session menu, Connect flow, empty state, or Settings — or be explicitly cut with PRD sync.

---

## 4. Label, order, and shortcut decisions

**Order (decided):** `Connect · Screenshot · Clipboard · Settings` — Connect first (only universally-live option; matches zero-step G9/US-001); Settings last (platform convention; Settings opens from any page per §3.3 Screen 4).

**Shortcuts (decided):**

| Keys | Action | Note |
|---|---|---|
| `Cmd/Ctrl+,` | Open Settings sheet | platform standard |
| `Cmd/Ctrl+K` | Connect / device picker | fast device switch for A/B/C |
| `Cmd/Ctrl+Shift+S` | Screenshot | avoids bare Cmd+S |
| `Cmd/Ctrl+W` | Disconnect (with confirm) | existing, §3.4 — keep |
| `F11` | Toggle full-screen | existing, §3.4 — keep |
| `Esc` | Reserved for UI, never forwarded to device | existing P4 rule, §3.3 |

`Cmd/Ctrl+Shift+V` (send clipboard) considered and **deferred** — low frequency, paste-key collision risk. Modifier guard already shipped (Mirror_View_Plan U2), so Cmd-combos can be intercepted; exact collision behavior with key forwarding was `unverified` at finding time — **test before shipping any new binding.**

**Label decided (2026-10-10, `@brand-guardian` verdict):** **"Screenshot"** — matches PRD F6.3 `openmirror screenshot`, App_Flow Screen 3 "Screenshot button", Privacy_Policy parity test, shipped toasts, and platform/Android ecosystem convention. "Snapshot" is reserved for internal state-capture language; it was never in code. All three mockups + both design docs updated in the same pass.

---

## 5. Dead-ends / recovery gaps in the redesigned flows (with status)

| # | Gap | Evidence | Status |
|---|---|---|---|
| 1 | Session controls homeless after toolbar removal | App_Flow §3.3 Screen 3 toolbar | ✅ Resolved → session menu (🔴-1) |
| 2 | First-run lands on blank frame | App_Flow §3.1 both journeys; §3.3 Screen 2 states | ✅ Resolved → pre-connect empty state (🔴-2) |
| 3 | **§3.4 back-nav rules are dead**: "Settings → Dashboard (always); Mirror View → Dashboard requires confirmation" reference removed screens | App_Flow §3.4 | 🟡 Open — rewrite: Settings sheet closes to surface; Mirror exit = Cmd/Ctrl+W confirm. → `technical-writer` |
| 4 | Connection-failed/Retry lived on dashboard device cards | §3.3 Screen 2 states; §3.5 Error row ("Red status badge + Retry/Diagnostics") | ✅ Re-homed → empty state + Connect flow (part of 🔴-2) |
| 5 | Manual WiFi IP entry lived on dashboard | §3.3 Screen 2 "Add device manually (IP entry)" | 🟡 Open — must live in Connect flow or Settings → Network, else manual-pair dead-end |
| 6 | Device rename/forget/diagnostics context menu | §3.3 Screen 2 device-card "..." menu | 🟡 Open — must live in Settings → Devices (full sheet rule) |
| 7 | **Dropped-session recovery — NOT a gap (verified)** | In-frame overlay: "Connection lost — Reconnecting…" + Try-again in every stall state; paused scrim; companion-paused overlay — all on the device frame, independent of dashboard | ✅ Survives unchanged (§3.3 Screen 3 edge cases) |
| 8 | Live key fingerprint / security panel lost with toolbar | F3.5, F4.8, US-008 (P1) | ✅ Reachable via Settings → Security ("Key fingerprint display", §3.2) — **full-sheet rule keeps this alive** |
| 9 | Audit/session-history export buried | US-010 (CLI export exists), §3.3 Screen 4 Privacy/Security | ✅ Not a dead-end: Settings sheet + CLI `sessions export` |
| 10 | Android Back/Recents keyboard gap | only bare `Home` binds (§3.3) | ✅ Covered by session menu; keyboard bindings still absent — accept or add later |

---

## 6. PRD-sync list — required by the recording cut

The recording cut contradicts the current docs. **Do not merge the cut without updating these** (AGENTS.md: PRD is source of truth; un-synced docs = lying source of truth):

**`docs/PRD`:**
1. **F6.4** — remove `openmirror record <output.mp4>` row from Feature Group 6 table.
2. **Example CLI block** under Feature Group 6 — remove the `openmirror record` line from the fenced example.
3. **US-016** (Yuki, P2) — remove the story row (or re-scope to "capture via OBS window capture" if the story is kept as a workflow note).
4. **§1.9 Feature Map** — "Session recording (MP4)" row: v1.0 ❌ / v2.0 ❌ (or delete row).
5. **§1.10 v1.0 scope** — remove "session recording" from the bullet list.
6. **F4.10** — wording says "screenshots **and recordings** contain the device frame area only" → screenshots remain; recordings clause becomes moot — reword or annotate.
7. *(Keep as-is: §1.11 non-goal "Screen recording with cloud sync/sharing" — still a non-goal; Persona D §1.3 role/need text — she still records via OBS; no success metric references recording.)*

**`docs/App_Flow`:**
8. §3.2 nav map — remove `Record toggle` from toolbar tree.
9. §3.3 Screen 3 — remove "Record" from toolbar Right cluster and "Start/stop recording" from primary actions.
10. §3.3 Screen 3 auto-pause edge case — remove recording-consent-dialog/finalize clause (session-end wording stays).
11. §3.5 — remove the `Recording` user-state row ("Red REC indicator").
12. *(Keep: §3.1 iOS journey "Recording indicator visible on phone" — that is the iOS system requirement, not app recording.)*

**`docs/Privacy_Policy.md`** (has a parity test — update in same change):
13. Remove/adjust "Recordings you explicitly start" storage row and all retention/deletion/outside-directory mentions of recordings.

**`docs/Backend_Schema`:**
14. `mirror_sessions.recording_path` column and `('recording_output_dir', ...)` app_settings seed — mark dropped/deprecated (migration, don't silently delete).

**`docs/TRD`:**
15. Capture row "Screenshots/recordings | Capture the device rect only (F4.10)" → screenshots only.

**Not to be rewritten:** `CHANGELOG.md` (historical record). **Retained replacement path:** OBS window-capture of the mirror window (Mirror_View_Plan U4) — reference it in the US-016 replacement note so Persona D has a documented workflow.

---

## 7. Handoffs

- → `ux-architect`: session-menu structure; §3.2/§3.3/§3.4 rewrites for the single surface; pre-connect empty-state IA
- → `persona-walkthrough-specialist`: walk A (first-run + device switch), D (OBS capture loop), E (fingerprint path) on the new model
- → `human-factors-specialist`: latency chip placement/persistence, auto-hide rhythm, session-menu reveal cost
- → `product-strategist` + `technical-writer`: recording-cut PRD sync (§6 list)
- → `brand-guardian`: ~~Screenshot vs Screenshot~~ **resolved: "Screenshot"** (verdict folded in above); "Send clipboard" naming — open
- → `accessibility-specialist`: honest-disabled reasons, stable 4-option layout, contrast of disabled states
- → `ui-designer`: visual design of empty state + session menu

---

## Reality Check

- **What is actually feasible right now?** The 4-option single surface: high confidence. Device-frame presentation ships (F4.9, `docs/screenshots/mirror-view.png`), auto-hide toolbar, snapshot, one-shot clipboard, and all Settings sections already exist — this is mostly removal and relocation, not new capability. Both blockers have concrete re-homing targets (session menu, empty state) built from already-documented content.
- **What is risky, expensive, slow, or blocked?** The ~40ms full-chain latency target: measured host leg ≈22.3ms before any device leg vs ≤15ms USB budget — a real optimization gap, not UX work. Clipboard phone→desktop is platform-blocked (Android 10+). Back-nav rule rewrite and manual-WiFi-entry re-homing are small but easy to forget.
- **What assumptions are probably wrong?** (a) "4 options are enough" — only holds because the session menu exists; don't cut it for minimalism. (b) Battery/notification chips — they don't exist; any agent adding them is inventing capability. (c) Users will read "Clipboard" as history-capable — it isn't; copy must say *send*. (d) ~40ms ships without the GPU readback fix.
- **What should be cut, delayed, or simplified?** Battery/notification chips (cut, permanently), clipboard-history expectations (cut by honest label), `Cmd+Shift+V` (defer), session timer (defer), any fifth option (reject — direction is exactly 4).
- **What would I regret building first?** A polished 4-option chrome without the pre-connect empty state and session menu — new users (US-001 P0) hit a blank frame at step 1 of both §3.1 journeys, and Android control users lose Back/Recents entirely.
- **Feasibility score:** **7/10** (the redesign; latency target alone: 5/10)
- **Recommendation:** **build now** — gated on the two 🔴 resolutions above being implemented as specified, the full-Sheets rule for Settings, and the recording-cut PRD sync landing with the cut itself.
