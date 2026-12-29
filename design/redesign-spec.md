# OpenMirror Redesign Spec — Single-Surface Model

**Status:** Track C implementation source of truth. Approved 2026-10-09 (direction), 2026-10-10 (spec frozen for implementation).
**Visual reference:** `design/mockups/concept-a.html` — **Concept A** (iPhone Mirroring literal, dark, tiny top icon dock with icons-only pills, latency chip, quiet secondary tier). `concept-b.html` / `concept-c.html` are rejected alternates; reference only.
**Scope:** Desktop app (Tauri + React/TS WebView). The four screens — Dashboard, Sessions, Devices, Settings — and their navigation are **removed entirely**. The app becomes a single surface. Recording is **cut entirely**.

## 0. Non-negotiables (from AGENTS.md / framework §2)

- End-to-end encryption preserved on every session path; no cloud dependency for USB/LAN.
- iOS stays Year-1 **read-only**; Android control only (Year 1).
- Local-first SQLite persistence unchanged (`app_settings` remains the single authority for privacy/security flags).
- **Exactly 4 primary options: Connect · Screenshot · Clipboard · Settings** (Settings = modal sheet, not a page). No 5th control; expansions go through popovers anchored to those 4, on-frame overlays, or the sheet.
- No invented capabilities: battery telemetry, device detail views, manual-IP add, and audio controls do not exist — see rules below. Never present what the code cannot do (honest-disable everywhere).
- Structure changes that contradict `docs/App_Flow` are flagged in §11 as doc-changes-needing-approval; this file is approved, the docs are not yet.
- Findings refs = file:line verified 2026-10-10.

---

## 1. Flow model — states S0–S10

The app is one surface. All "screens" are **states of that surface**, not routes. Router collapses to `/` (or state-only); `/dashboard`, `/session/:deviceId`, `/settings`, `/settings/:section`, `/onboarding` and the catch-all redirect are removed (`crates/desktop/src/App.tsx:40-48`). `Sidebar.tsx` and `Topbar.tsx` are deleted (their `/devices` and `/sessions` links are already dead — no such routes exist).

### 1.1 Persistent chrome (all connected/disconnected states)

- **Top icon dock** (Concept A `.rail`, `top:18px; left:50%`): latency/status chip + primary tier (4 icons-only pills) + quiet secondary tier (mounted only while connected). Dock padding/gaps remain the Tauri drag region; the strips pass taps through to the device (App_Flow §3.3:171 constraint preserved). **Dock is persistent — the old 3s auto-hide toolbar rule (App_Flow:167) is dropped** (doc change, §11).
- **Device frame**: F4.9 presentation (native aspect, bezel, floating over theme backdrop) — unchanged (TRD §2.1).
- **Status chip**: connection dot + latency (`amber >100ms`, tooltip "High latency — check your network"). Visual-only (`aria-hidden`); the persistent sr-only announcer stays canonical (existing a11y contract).
- On-frame overlays (anchors unchanged: `data-overlay="connection|stalled|paused|readonly|sas"` inside the frame).

### 1.2 State table

| State | Trigger to enter | What renders |
|---|---|---|
| **S0 First launch** | Launch, onboarding flag unset (`Onboarding.tsx:5` — localStorage today; migrate to SQLite `app_settings` at implementation) | Welcome overlay on the surface: 5 condensed steps (content from `pages/Onboarding.tsx:7-38`), "Skip for now" → writes flag → S1. Not a route. |
| **S1 Disconnected (idle)** | Launch after S0; Disconnect complete; session teardown | Empty-device frame + hint card (§3), dock with Connect (primary), Screenshot/Clipboard/secondary tier honest-disabled, chip in `off` state |
| **S2 Connect popover open** | Click **Connect** pill | Device picker popover anchored under the Connect pill: sections *USB* (500 ms refresh) / *On this network* (mDNS 5 s, hidden when `wifi_discovery_enabled` off) / *Recent* (last 5). Rows = former DeviceCard: icon, name/nickname, OS badge, transport badge, status dot (green/yellow/red), Connect button, `…` menu (**Forget** → `revoke_trusted_peer`). Empty state: "Plug in a device" + "Enable WiFi discovery" + "Set up iPhone" (→ §5). Error row: message + Retry. Esc/click-out → S1 |
| **S3 Connecting** | Row Connect (`forward_port` USB / `connect_wifi`) or first-sighting auto-connect (`autoConnectUsb`, Android USB only — never WiFi, never mid-session: `Dashboard.tsx:106-117`) | Hint card flips to "Connecting… / Approve the pairing on your device." + spinner (Concept A `data-conn="connecting"`); Connect pill = cancel; row shows spinner. **Exit:** success → S4 or S5/S6; failure → S9 |
| **S4 SAS / TOFU verification** | Handshake complete, trust unknown | **Blocking modal overlay** anchored on the device frame (never covered by the sheet — z-order rule). Content = `SecurityPanel.tsx` today: encryption status ("ChaCha20-Poly1305 · X25519 · HKDF-SHA256"), fingerprint (grouped hex/words), **"I've verified this code"** → `verify_fingerprint` → S5/S6; **Reject** → `reject_fingerprint` → S1 + audit `sas_rejected` (`SecurityPanel.tsx:26-33`). Trusted peers skip S4 (auto-verify) |
| **S5 Connected — Android RW** | S4 pass / trusted auto-trust | Live frame; chip `on` (dot + latency + session timer); secondary tier mounted; dock Connect pill → `is-linked` treatment, click opens **session menu** (§2); full input forwarding active |
| **S6 Connected — iOS RO** | iOS session up | Same as S5 + read-only banner on frame bottom (`data-overlay="readonly"`, `SessionView.tsx:1533-1545`); nav/clipboard/rotate honest-disabled with "iPhone mirroring is view-only"; Screenshot allowed (display-only) |
| **S7 Reconnecting / Stalled** | Stream gap >2s or connection drop | In-frame overlay (`data-overlay="connection"` / `"stalled"`, `SessionView.tsx:1423-1490`): "Connection lost — Reconnecting…", ticking seconds for stalled, "Couldn't reconnect" + **Try again** (present in every stall state). Exit: resume → S5/S6; give-up → S9 |
| **S8 Paused** (opt-in, default off) | Inactivity window elapses (`auto_pause_minutes`, SQLite) | Full-frame `bg-black/85` scrim (`data-overlay="paused"`, `SessionView.tsx:1492-1531`): "Paused — no activity for N minutes" / "Reconnecting…" / "Couldn't reconnect + Try again"; session really ended (audit `auto_pause`, input blocked). Any activity or Resume → single-flight resume → S5/S6. **Recording-consent dismissal clauses removed** (old App_Flow:201) |
| **S9 Error** | Connect failure / unrecoverable drop | In-frame error overlay + Connect popover row error + Retry; dismiss → S1. Audit reason unchanged (`connection_lost` vocabulary) |
| **S10 Settings sheet open** | Click **Settings** / `Cmd/Ctrl+,` | Modal sheet over any state (§4). **Session keeps running in background** (App_Flow §3.4:247). Esc/close → exact prior state. Sheet may not cover S4 (S4 wins z-order) |

### 1.3 Transition table

| From | Event | To | Exit / failure path |
|---|---|---|---|
| S0 | Start / Skip | S1 | flag written (SQLite) |
| S1 | Connect pill | S2 | Esc / click-out → S1 |
| S2 | device row → Connect | S3 | Cancel → S1; row error → stay S2 + Retry |
| S2 | deep link `openmirror://device/<serial>` (App_Flow:255 — **not implemented in code; report gap**) | S3 | same as above |
| S3 | handshake + trust unknown | S4 | — |
| S3 | failure | S9 | Retry → S3; dismiss → S1 |
| S4 | Verify | S5/S6 | Reject → S1 (`sas_rejected`) |
| S4 | trusted peer match | S5/S6 | auto-verify, no prompt |
| S5/S6 | stream drop | S7 | Try again → S3; fail → S9 |
| S7 | frames recover | S5/S6 | — |
| S5/S6 | idle N min | S8 | any activity → resume → S5/S6 or stay S8 on failure |
| S5/S6 | Connect pill click | session menu popover (§2) | Esc → surface |
| S5/S6 | Disconnect (menu row / secondary-tier icon / `Cmd/Ctrl+W`) | confirm dialog → stop_session (`user_stop`) | Cancel/Esc closes dialog, session lives |
| any | `Cmd/Ctrl+,` | S10 | Esc → prior state |
| any | `Cmd/Ctrl+K` | S1→S2 (disconnected) or session menu (connected) | Esc → prior state |
| any | `Cmd/Ctrl+Shift+S` | Screenshot (no state change) | no-op + reason when disabled |
| S1 | first launch | S0 | — |

---

## 2. Toolbar → session-menu replacement map

Old session toolbar (App_Flow §3.3:167-171, `Toolbar.tsx` keys) is gone. The **session menu** is a popover anchored to the **Connect pill while connected** (Concept A `is-linked` state). Header: device name + transport badge. Rows:

1. **Disconnect** (first row → confirm dialog)
2. — *Android nav cluster:* **Back · Home · Recents** (iOS/paused honest-disabled)
3. — *Presentation:* **Rotate · Scale cycle (Fit / Native 1:1 / Integer 2x) · Window size (720p / 1080p / Fit to device)**
4. — *Security line:* encryption status text → opens **Sheet → Security** (single destination; the line is an entry, not a duplicate destination)
5. — *Audio (future, not built now):* Mute · Volume — subsection mounts **only** when audio handlers ship (old toolbar condition "only when handlers wired")

| Old toolbar control | New home | Honest-disable / notes |
|---|---|---|
| Back / Home / Recents (raw keycode 4/3/187) | Session menu §2.2 | iOS: "iPhone mirroring is view-only"; paused: "Session paused". **Bare Home key keeps its existing dual semantics** (App_Flow:181) — never removed |
| Mute / Volume | Parked — session menu Audio subsection when audio ships | Not designed into the 4 pills now |
| Rotation toggle | Session menu §2.3 **+ secondary-tier icon** (Concept A) | Keeps shipped reason: "device-side rotation is not implemented yet" / view-only |
| Scale selector | Session menu §2.3; default lives in Sheet → General (`defaultScaleMode`) | Fit/Native/Integer unchanged |
| Window size menu | Session menu §2.3 | "Fit" needs a live frame (App_Flow:170) |
| Screenshot | **Screenshot pill** (primary tier) | Direct click → PNG, device frame only (F4.10, Rust `take_screenshot`) |
| **Record toggle** | **CUT** (§7) | No state, no chip, no consent dialog |
| Security button (slide-in panel) | 3 sanctioned placements: **S4** (in-flow blocking verify), **Sheet → Security** (fingerprint block §4.1), session-menu security line (entry link) | Old `SecurityPanel` dialog retired; content moves to S4 + sheet |
| Disconnect | 3 sanctioned entries, **one handler**: session-menu row 1 · secondary-tier icon (Concept A `btnDisc`) · `Cmd/Ctrl+W` (unchanged, `shortcuts.ts:11`) | Duplicate entries called out deliberately — confirm dialog shared |
| Device name + transport badge + iOS read-only badge | **Status chip** (top of frame/dock) | |
| Session timer + latency readout | **Status chip** | Latency amber >100 ms |
| Toolbar drag region | **Dock padding/gaps** | Hidden bar never drags (App_Flow:171) |
| Toolbar auto-hide after 3s | **Dropped** — dock persistent | Doc change (§11) |

**Sanctioned duplicate entries (called out, not silent):** Disconnect (menu / secondary icon / `Ctrl+W`), Rotate (menu / secondary icon), Security (S4 / sheet / menu line). Each is one implementation with multiple entries.

---

## 3. Pre-connect empty state + honest-disabled rules

### 3.1 Empty state (S1) — Concept A `.hint`

Inside the device frame (`#hint`, `hint-card`):

- **Title:** "Plug in a device"
- **Body:** "USB or the same Wi-Fi network. Pairing stays between the two of them."
- **Primary button** → opens the Connect picker popover (S2).
- **ADB-error variant:** title stays, body = `EmptyState` error text ("ADB error: …" / "Plug in a device via USB with USB debugging enabled, then run `adb start-server`." — `Dashboard.tsx:129-136`).
- **Connecting flip:** title "Connecting…", body "Approve the pairing on your device.", spinner replaces icon, button hidden (Concept A `data-conn="connecting"`).
- **Connected:** hint hidden (`body[data-conn="on"] .hint {display:none}`).
- Copy is brand-guardian territory; structure is fixed here.

### 3.2 Honest-disabled rules (capability-honest — reason text mandatory)

| Control | Disabled when | Reason text (data-tip / aria-describedby) |
|---|---|---|
| **Screenshot** | Not connected; connecting; S7/S8 (paused/stalled — no live frame) | "Connect a device first" / "Session paused" / "Waiting for a live frame" |
| **Clipboard** | Not connected · paused · **iOS** · SAS-unverified | "Connect a device first" / "Session paused" / "iPhone mirroring is view-only" / "Verify the device first" (command-level SAS gate stays fail-closed: `input.rs:349-361`) |
| **Secondary tier** (Disconnect, Rotate, Authenticate) | Not connected | "Connect a device first" (Concept A already renders these `is-off`) |
| **Rotate** | iOS · paused · device-side no-op | shipped reasons unchanged |
| **Scale/Window "Fit"** | no live frame | "Waiting for a live frame" |
| **Session-menu nav cluster** | iOS · paused | "iPhone mirroring is view-only" / "Session paused" |
| Disabled click | always | shows the tooltip (Concept A motion #22) — never a silent no-op |

Rules: disabled = `aria-disabled="true"` + reason, never `disabled` attribute on icon buttons (tooltip must still show); enabled/disabled flips animate only transform/opacity (Concept A motion spec).

---

## 4. Settings = full modal sheet (S10)

Modal sheet (Concept A `#sheet`: `role="dialog"`, `aria-modal="true"`, slides from bottom, spring curve; header "Settings" + "Applies to this window" hint). Radix Dialog: Esc closes, focus trapped, return focus to opener. **6 sections** (Radix Tabs, one column list — section list from old `Settings.tsx:11-18` preserved):

### 4.1 Security — the fingerprint block (REQUIRED; code lacks it today)

Old code's Settings → Security has SAS toggle + auto-pause + trusted devices but **no fingerprint display** (`Settings.tsx:98-140`); the only fingerprint view was the toolbar Security dialog (`SessionView.tsx:1238,1563`). Removing the toolbar without this block dead-ends **US-008** and App_Flow §3.3:18. Content:

- **Encryption status row:** "Encrypted session — ChaCha20-Poly1305 · X25519 · HKDF-SHA256" or "Not encrypted" (data: `session.encryption`, `sessionStore`).
- **Fingerprint block:** `session.fingerprint`, rendered grouped (existing `fp.match(/.{1,3}/g)?.join(" ")` treatment, `SecurityPanel.tsx:84`), selectable text; caption "Verify this code matches what is displayed on your device."
- **Verification state:** unverified → button "I've verified this code" (`verify_fingerprint`) + "Reject" (`reject_fingerprint`); verified → "Verified" success panel. While S4 is open, the sheet's block mirrors state read-only (S4 owns the blocking flow; sheet cannot cover S4).
- **No session:** block shows last-known/empty state — "Connect a device to view its session fingerprint." (Session fingerprint only; desktop `key_pairs` identity fingerprint is **out of scope — do not invent**.)

### 4.2 Full section list

| Section | Contents (source) | Storage |
|---|---|---|
| **General** | Theme (Auto/Light/Dark segmented), launch at login, tray toggle, auto-connect USB, default scale mode (Fit/Native/Integer), default codec (H.264/H.265) — App_Flow:212-219 | theme: settingsStore; rest `app_settings` |
| **Devices** | Paired-device registry: nickname, platform/transport badges, per-device resolution/bitrate, **Remove/Forget** (→ `revoke_trusted_peer`), **iOS setup guide button** (§5) — App_Flow:71-74. Code today = placeholder (`Settings.tsx:91-96`) → implementation gap to close | `devices` table |
| **Security** | **Fingerprint block (§4.1)**, Require-SAS toggle, inactivity auto-pause (Off/1/5/15 min), Trusted devices list + Revoke / Revoke & disconnect (confirm dialogs) — App_Flow:75-78, 221-225 | `app_settings` + trusted_peers file |
| **Privacy** | Retention (7/30/90/Forever), Clear session history (confirm + row count), control-input audit opt-in (kind+time only; kinds touch/key/scroll/rotate/**clipboard**), crash-report opt-in, policy text — `PrivacySettings.tsx`. **All "recordings" copy removed (§7)** | `app_settings` (SQLite, parity-pinned to `docs/Privacy_Policy.md`) |
| **Network** | WiFi discovery toggle, port config, relay config (Year 2, shown disabled) — App_Flow:79-82 | `app_settings` |
| **About** | Version + changelog, open-source licenses, telemetry opt-in — App_Flow:83-86 | `app_settings` |

Session continues while the sheet is open (App_Flow §3.4:247). Sheet opens from any state incl. S5/S6.

---

## 5. iOS setup guide overlay (2 entries)

Screen 5 content (App_Flow:234-243) becomes an **overlay**, not a route:

1. iTunes / Apple Mobile Device Support (Windows only — link out)
2. "Install OpenMirror on iPhone" — QR to App Store
3. "Connect via USB" — Trust prompt
4. "Start mirroring" — Control Center → Screen Recording (device-side instruction; **ReplayKit — keep wording**)

**Two sanctioned entries (one destination):**
1. **Connect popover** empty state → "Set up iPhone" link (S2 → overlay).
2. **Sheet → Devices** → "iOS setup guide" button (S10 → overlay).

Entry from first-launch onboarding: S0 welcome leads here too (same overlay instance).

---

## 6. Clipboard + shortcuts

### 6.1 Clipboard = one-shot "Send clipboard" (no history)

- Click **Clipboard pill** → small preview popover (Concept A `#pop`): text read from OS clipboard **inside the click gesture** (`navigator.clipboard.readText()`, WebKitGTK activation gate — `SessionView.tsx:719-743`), shown in an editable field; **Send** → `send_clipboard` → validated (`validate_clipboard_text`: non-empty, ≤ 262 144 bytes, `CLIPBOARD_TEXT_MAX_BYTES`) → encrypted `ControlEvent` variant 5 → device `setPrimaryClip` (`EXTRA_IS_SENSITIVE`).
- **No history:** nothing persisted, no list of past sends, `text_value` column never written (Backend_Schema:96). Audit row = kind `"clipboard"` + timestamp **only**, under the default-off "Log control inputs to session history" opt-in (`input.rs:395`).
- Content never rendered outside the preview field, never logged, never stored.
- Read failure → toast "Couldn't read the clipboard" (existing). Send failure → "Couldn't send clipboard text".
- Esc closes popover; disabled states per §3.2. Clipboard pill = direct-open popover (one pill, one action, one confirmation shell — not a feature surface).

### 6.2 Shortcuts map

| Chord | Action | Status |
|---|---|---|
| `Cmd/Ctrl+,` | Toggle Settings sheet (S10) | **new** |
| `Cmd/Ctrl+K` | Toggle Connect: disconnected → open device picker (S2); connected → open session menu | **new** |
| `Cmd/Ctrl+Shift+S` | Screenshot (device-frame PNG) | **new** |
| `Cmd/Ctrl+W` | Disconnect with confirm dialog | existing — keep (`shortcuts.ts:11`) |
| `F11` | Toggle element-fullscreen of session root; refused while a dialog is open | existing — keep |
| `Home` (bare) | Android system Home (Shift/Ctrl/Alt keep text semantics — App_Flow:181) | existing — keep |
| `Escape` | Close topmost popover/sheet/dialog; exit fullscreen; never forwarded to device (P4) | existing — keep |

**Implementation rule:** all new chords are added to `isUiShortcut()` in `crates/desktop/src/lib/shortcuts.ts` (single source) so they are consumed by the window handler and never leak to the phone as raw keys. Accelerator labels rendered from the same file.

---

## 7. Recording removal — complete scope

Feature is cut from desktop UI, CLI, backend, docs, and tests. Enumerated true positives (verified 2026-10-10); **do not touch the keep-list in §7.3**.

### 7.1 Code + tests (true positives)

**Core**
- `crates/core/src/lib.rs:5` — `pub mod recording;`
- `crates/core/src/recording.rs` — **entire file** (Recorder, `resolve_recording_path`, `sweep_recordings`, incl. `test_recorder_stdin_receives_annex_b_nal_bytes` — but see §7.4 before deleting the sweep)
- `crates/core/tests/privacy_tests.rs:124, 269, 277` — guards referencing `record.rs` (the encrypted-transport pattern test keeps `stream.rs`, drops `record.rs`)

**CLI**
- `crates/cli/src/record.rs` — **entire file**
- `crates/cli/src/main.rs:7` (`mod record;`), `57-58` (`Record` command variant), `262-270` (dispatch: `resolve_record_output` :264, progress print :266, `record::record` :269), `330` (`fn resolve_record_output`)

**Desktop Rust backend**
- `crates/desktop/src/commands/recording.rs` — **entire file**
- `crates/desktop/src/commands/mod.rs:9` (use Recorder), `:16` (`pub mod recording`), `:29` (re-exports `start_recording, stop_recording, write_frame_to_recorder`), `:60-61` (`RecordingState` + `recorder` field), `:130-133` (impl/init)
- `crates/desktop/src/commands/session.rs:13` (import), `:140` (state param), `:310` (clone), `:340-341` (`write_frame_to_recorder` call)
- `crates/desktop/src/commands/privacy.rs:70` (sweep signature param), `:88` (`recordings_dir()` arg), `:291-300` (doc + `recordings_dir` parameter), `:302-304` (recorder probe), `:331-336` (skip + `sweep_recordings` call), tests `:421, :436, :453, :464-492` (open-recorder passes — rewrite per §7.4)
- `crates/desktop/src/lib.rs:76-77` (`collect_commands` registration), `:100` (`.manage(Arc<new(RecordingState>)`), `:120-128` + `:140` (startup/hourly retention sweep `recordings_dir()` args — adjust per §7.4), `:213-214` (test-export command list)

**Desktop UI**
- `crates/desktop/src/pages/SessionView.tsx`: `132-135` (state), `179-180` (ref), `446-457` (disconnect finalize), `480-496` (pause finalize), `625-671` (`handleRecordToggle` + `startRecording`), `873, 894` (fullscreen guard deps), `1239-1250` (Toolbar props), `1283-1300` (REC badge block), `1345-1349` (aria-live region), `1574-1600` (consent dialog), comments at `159, 501, 542, 625, 633, 648`
- `crates/desktop/src/components/Toolbar.tsx:31-33` (prop), `:78` (destructure), `:104` (`stopKey`), `:128` (`keys.push("record")`), `:472-486` (record button block) — whole Toolbar is replaced by §2 anyway
- `crates/desktop/src/pages/Settings.tsx:132-133` — auto-pause copy **split**: delete "…any active recording is saved." KEEP "Your phone keeps its own screen-recording indicator…" (device-side — keep-list)
- `crates/desktop/src/components/PrivacySettings.tsx:122, 143, 151, 172, 253, 261` — recordings wording in retention/clear/policy copy (parity-pinned)

**Generated bindings (re-export after removal, do not hand-edit)**
- `src/bindings.ts:355, 363` and `crates/src/bindings.ts:355, 363` (`start_recording` / `stop_recording`)

**Tests**
- `crates/desktop/tests/accessibility/a11y.spec.ts:13-14` (suite header), `:113, :121` (label "Keep session history and recordings for" — label text changes, test survives), `:167-176` (consent dialog scan), `:179-207` (recording-state axe scans), `:357-358`, `:362-412` (`recording consent` describe block incl. Escape test)
- `crates/desktop/tests/flows/hf-findings.spec.ts:224-249` (record honest-disable test), `:468-498` (record consent within larger test) — `:452` "record a touch" = verb, keep
- `crates/desktop/tests/flows/auto-pause.spec.ts:3, 55-60` (consent-dismissal premise), `:74-81` (record gating assertions) — pause test itself stays, these clauses go
- `crates/desktop/tests/flows/session-flow.spec.ts:250` (comment referencing record consent)
- `crates/desktop/tests/flows/privacy-settings.spec.ts:15` (label text), `:47` (comment)
- `crates/desktop/tests/support/tauri-mock.ts:257` (comment) — `RecordedTouch` (:62,:75,:444) = keep-list

### 7.2 Docs — 15 primary locations

| # | Location | What |
|---|---|---|
| 1 | `docs/PRD:114` | F4.10 "screenshots **and recordings**" → screenshots only |
| 2 | `docs/PRD:131, 141` | F6.4 `openmirror record` row + CLI example line — delete |
| 3 | `docs/PRD:188` | US-016 — delete row |
| 4 | `docs/PRD:277` | Feature Map row "Session recording (MP4)" — delete |
| 5 | `docs/PRD:298` | v1.0 scope "…CLI, session recording, audio…" — drop phrase |
| 6 | `docs/PRD:314` | Non-goal "Screen recording with cloud sync / sharing" → plain "Session recording" non-goal |
| 7 | `docs/App_Flow:59` | Nav map "Record toggle" |
| 8 | `docs/App_Flow:170` | Toolbar cluster "…Screenshot, Record, Security, Disconnect" |
| 9 | `docs/App_Flow:194` | Primary action "Start/stop recording" |
| 10 | `docs/App_Flow:201` | Auto-pause: remove "recording-consent dismissed / finalized first" clauses |
| 11 | `docs/App_Flow:270` | §3.5 state row "Recording" — delete |
| 12 | `docs/TRD:43` | §2.1 table "Screenshots/recordings" row |
| 13 | `docs/Implementation_Plan:19` | Phase 11 focus "session recording" |
| 14 | `docs/Implementation_Plan:310` | CLI `openmirror record […]` block line |
| 15 | `docs/Implementation_Plan:355, 366-372, 419` | Phase 11 goal + "Session Recording Deliverables" block + M11 milestone |

**Secondary doc surfaces (also must change):** `docs/Mirror_View_Plan.md:24, 50, 155, 218, 221, 225, 227, 272, 338, 384, 387` · `docs/Backend_Schema:159` (seed `recording_output_dir`) — `:76` stays per §7.4 · `docs/Privacy_Policy.md:39, 48, 52-54, 58, 62` · `docs/compatibility.md:148, 151` · `README.md:108-109` · `docs/PRD:44-50` (persona D reframe: recording workflow → OBS window-capture of the OpenMirror window, story already at `docs/compatibility.md:134` — reframe, do not delete persona D).
**Not edited (historical, append-only):** `CHANGELOG.md`, `docs/Build Progress.md` — add a removal entry; never rewrite history.

### 7.3 False-positive keep-list (DO NOT DELETE)

- **ReplayKit / iOS "Screen Recording" (system requirement for mirroring):** `App_Flow:32, 34, 203, 243` · `TRD:225` · `Backend_Schema:289` · `Implementation_Plan:250` · `ios-app/OpenMirrorApp/StatusView.swift:87-88` · `ios-app/OpenMirrorApp/OnboardingView.swift:14-30` · `docs/compatibility.md:29` · `crates/desktop/src/commands/device.rs:72` + `src/bindings.ts:39` / `crates/src/bindings.ts:39` (comment: MediaProjection/"screen-recording consent") · `SessionView.tsx:1442` (banner copy) + `:152, :501` (phone's own indicator comments) · `Settings.tsx:133` (second clause only).
- **mDNS "TXT record":** `Implementation_Plan:191, 213, 256, 394, 396` · `android-server/companion-apk/.../MdnsAdvertiser.kt:24`.
- **Audit "record":** `record_control_event` + comments (`commands/input.rs:28-52` etc.), `control_events` column comments (`Backend_Schema:90, 96, 331`), `Privacy_Policy.md:76` ("recorded only as event kind"), "session record" wording (`PrivacySettings.tsx:79, 150, 171`).
- **TypeScript `Record<K,V>`:** `settingsStore.ts:38` · `Topbar.tsx:5` (dies with Topbar anyway) · `DeviceCard.tsx:13, 20` · `tauri-mock.ts:78` · `render-storm.spec.ts:33` · `bindings.ts:416-417`.
- **Verbs / unrelated:** "record evidence in PR" (`Mirror_View_Plan.md:266`), "records the baseline" style history prose (`Build Progress.md`, `CHANGELOG.md`), `pair_records` (`Implementation_Plan:454-455`), `AudioRecord`/`MediaRecorder` audio (`Implementation_Plan:290`), OBS external recording story (`compatibility.md:134`), `key_state.rs:104` `record_tx_frame` (rekey accounting), PRD `US-014` (`:186`) — Yuki mirrors for her own OBS recording; stays.

### 7.4 Decisions

- **`mirror_sessions.recording_path` (Backend_Schema:76):** **stop writing; keep the column.** The field is already effectively dead — created as `None` and never updated (`crates/core/src/storage/sessions.rs:29, 67, 327`). No migration, no schema churn (smallest correct change). Document the column as legacy/unused in Backend_Schema at doc-update time. Remove the `app_settings` seed `'recording_output_dir'` (`Backend_Schema:159` — zero code readers).
- **Legacy-mp4 sweep:** user files under `<data>/openmirror/recordings/` may exist on installed systems; `docs/Privacy_Policy.md` promises retention-driven deletion. **Keep the file sweep** after the writer is removed: simplify `run_retention_sweep` to always sweep files (drop the `recorder.is_some()` skip and its tests: `privacy.rs:302-304, 331-332, 464-492`), keep the legacy-deletion tests (`:421-444`), drop `RecordingState` from the signature. **Requires `@privacy-reviewer` sign-off in the removal PR.** Deleting the sweep silently would strand legacy recordings forever.

---

## 8. Approved visual reference — Concept A (`design/mockups/concept-a.html`)

Approved direction: **iPhone Mirroring literal, dark**. Rules lifted from the mockup — implementation follows the mockup for *look*, this spec for *behavior*:

- **Tiny top icon dock** (`Concept A .rail`): `position:absolute; top:18px; left:50%` — glass pills over the backdrop, never over the device frame's tap area.
- **Icons-only pills:** `.rail .pill {width:40px; height:40px}` with `.lbl {display:none}`; labels surface as tooltips (`[data-tip]` → `.is-off` shows the honest-disable reason on hover/focus). Accessible names via `aria-label` always.
- **Primary tier (the 4 options):** `#btnConnect` (`is-primary` accent), `#btnSnap`, `#btnClip`, `#btnSet`. Connect pill state treatments: `is-primary` (disconnected) → spinner (connecting) → `is-linked` accent (connected, opens session menu).
- **Latency chip** (`#latency`, `aria-live` visual-only handled per §1.1): dot state machine `off → connecting → on` (Concept A `body[data-conn]` rules, `.chip`/`.chip-dot`), latency value only in `on`.
- **Quiet secondary tier** (`.tier-sec`): icon-only **Disconnect · Rotate · Authenticate**, mounted only while connected (hidden/disabled otherwise). Quick-tier duplicates of session-menu rows are sanctioned (§2).
- **Empty/connecting hint card** inside the frame (§3.1).
- **Settings sheet** slides from bottom (Concept A `#sheet`, spring `cubic-bezier(.32,.72,0,1)`, 420ms in / 340ms out).
- **Motion spec** (header comment, lines 2-24): single spring curve; animate **transform/opacity only**; press = 90ms scale .965; disabled tooltip 180ms; spinner 900ms linear. No other curves.
- Concept A's mockup JS flips `#btnConnect` `aria-label` to "Disconnect" when connected — **superseded by this spec**: connected click opens the **session menu** (§2); Disconnect lives in menu row 1 (+ sanctioned secondary-tier icon). Do not copy the mockup's direct-disconnect handler.
- Concept A's sheet mockup shows a condensed switch list — **superseded**: full 6-section content per §4.
- Concept A's clipboard popover field = the one-shot preview (§6.1), **not** a history surface.

---

## 9. Navigation delta + dead-end fixes

**Removed:** routes `/dashboard`, `/session/:deviceId`, `/settings(*/:section)`, `/onboarding`, catch-all; `Sidebar` (incl. dead `/devices`, `/sessions` links — `Sidebar.tsx:13-14`); `Topbar` (theme cycle moves to Sheet → General).
**Added:** session-menu popover (Connect anchor, connected); iOS guide overlay (§5); welcome overlay S0; **fingerprint block in Sheet → Security (§4.1)**.
**Moved:** device hub → Connect popover; Settings page → modal sheet; Security dialog → S4 + sheet + menu line; toolbar secondaries → session menu; theme → Sheet → General; Screen 5 → overlay.
**Cut:** recording (§7); Dashboard Recent-Sessions list; device-detail drawer; Diagnostics menu item (documented, unwired); manual-IP add (documented, never built — future home = Connect popover footer, do not build now).
**Open gaps (report, do not paper over):** deep link `openmirror://device/<serial>` unimplemented; battery status has zero capability (no schema field, no device reporting — never show it); mute/volume await audio handlers; rename prop exists but is never passed (`DeviceCard.tsx:133`) → home is Sheet → Devices.

---

## 10. Journey mapping (implementation view)

| Journey (source) | Lives in |
|---|---|
| First-time Android: plug-in → auto-detect → APK deploy → mirror → type → latency → fingerprint → end → auto-reconnect (App_Flow §3.1:10-20) | S1 hint + S2 row (or direct S3 via auto-connect) → S3 → S5 · input on surface · chip · Sheet→Security §4.1 · Disconnect → S1 · next launch S1→S5 |
| First-time iOS (App_Flow §3.1:26-34) | S0 → §5 overlay (2 entries) → S3 → S6 + read-only banner; ReplayKit wording kept |
| Pairing + TOFU/SAS (TRD §2.7, US-003) | S4 blocking overlay (first connect) + Sheet→Security (Require-SAS, fingerprint, trusted peers) |
| Start / stop session (US-001) | Connect pill → S2 → S3 · session menu Disconnect / `Ctrl+W` → confirm → S1 |
| Multi-device (F4.2, F5.5 Year-2) | S2 sections USB / Network / Recent; single active session |
| Trusted devices / revoke (App_Flow:225) | Sheet → Security → Trusted devices (+ Revoke & disconnect when live) |
| Privacy + audit log (US-010, App_Flow:227-232) | Sheet → Privacy (retention, clear, control-input opt-in incl. `clipboard`, crash consent, policy); export = CLI |
| Clipboard (App_Flow:183) | Clipboard pill, one-shot preview (§6.1) |
| Theme / display (App_Flow:214-219) | Sheet → General |
| Auto-pause (App_Flow:201, 224) | Sheet → Security select + S8 overlay |
| Error / offline (App_Flow §3.5:269-271) | S9 + S2 error rows; Offline (app) = no UI change (USB/LAN unaffected) |
| Screenshot (F4.10) | Screenshot pill |
| Recording (US-016, F6.4) | **CUT** — replacement story: OBS window-capture (`compatibility.md:134`) |
| Full-screen demo (US-005) | F11 unchanged |
| CLI/automation personas B/E (US-006/007/012/019/020) | Outside the surface (CLI unchanged); telemetry opt-in → Sheet → About |

---

## 11. Docs-to-change list (feeds the doc-update step; user-approved flow, docs not yet edited)

**`docs/PRD`:** §1.3 Persona D (44-50, reframe) · §1.5 F4.10 (114), F4.2 (107 → device picker), F4.4 (108 → session menu), F4.8 (112 → sheet/S4), **new F4.x "four persistent controls"** (PRD addition — needs approval flag), F6.4 + example (131, 141) · §1.6 US-016 (188) · §1.9 Feature Map (277) · §1.10 v1.0 scope (298) · §1.11 Non-goals (314).
**`docs/App_Flow`:** §3.1 both journeys (9-35) · §3.2 Navigation Map (39-93 — full replacement) · §3.3 Screen 1 (97-117 → overlay), Screen 2 (119-157 → Connect popover), Screen 3 (159-204: toolbar block 167-171 → dock + chip + session menu; remove Record 170/194; Security panel 62-64 → S4/sheet; strip recording from 201; **auto-hide rule 167 dropped**), Screen 4 (206-232 → modal sheet), Screen 5 (234-243 → overlay + 2 entries) · §3.4 (245-255: navigation rules, shortcuts table gains the 3 new chords, deep-link status) · §3.5 User States (259-272: delete Recording row 270, restate treatments, add sheet/popover-open states).
**Secondary:** TRD §2.1 (43) · Implementation_Plan (19, 124-130 → popover deliverable, 310, 355/366-372, 419) · Backend_Schema (76 comment, 159) · Privacy_Policy (39-62) · Mirror_View_Plan (rows in §7.2) · compatibility.md (148, 151) · README (108-109).

---

## 12. Implementation order (Track C)

1. **Recording removal PR first** (§7): code + tests + parity copy + docs 15 — lands green before surface churn. `@privacy-reviewer` signs §7.4 sweep.
2. Router collapse: single surface, delete Sidebar/Topbar/routes/Onboarding route; keep `Toaster`, theme init. No new crates, no new Tauri commands — wire existing ones only.
3. Dock + status chip (port chip logic, `SessionView.tsx:1301-1340`) + empty/connecting hint (§3).
4. Connect popover (port `useDeviceDiscovery` + `Dashboard.tsx:17-117` state machine unchanged).
5. Session menu on the Connect anchor (port Toolbar handlers + honest-disable reasons; record key gone) + secondary tier.
6. Settings modal sheet (reuse `Settings.tsx` tab content; **add fingerprint block §4.1**).
7. Clipboard preview popover (§6.1) + Screenshot pill + shortcuts (§6.2 → `shortcuts.ts`).
8. S0 welcome overlay + §5 iOS guide overlay.
9. Playwright rewrite: Sidebar/Dashboard/toolbar/record specs → dock/popover/sheet selectors; keep honest-disable, pause, SAS, privacy-parity coverage.
10. Handoffs: `@ui-designer` (dock/sheet polish vs concept-a), `@brand-guardian` (all copy), `@accessibility-specialist` (popover→sheet→S4 focus order), `@human-factors-specialist` (2-tap session-menu depth), `@code-reviewer` (every diff), `@technical-writer` (§11 docs).

**Constraints that must hold at every step:** E2E on every session path · no cloud in USB/LAN · iOS read-only honest-disables · Android control only · SQLite single-source privacy/security flags · SAS gate stays command-level fail-closed · audit vocabulary unchanged (`user_stop / auto_pause / connection_lost / sas_rejected`, kinds incl. `clipboard`) · smallest correct diff.

---

### Reality Check
- **What is actually feasible right now?** Everything structural: all destinations exist as shipped code (discovery, session, SAS, chip, overlays, sheet content); only placement moves. Recording removal is mechanical and fully enumerated (§7.1/§7.2 verified against the tree today).
- **What is risky, expensive, slow, or blocked?** The Playwright suite (~125 specs) is built around Sidebar/Dashboard/toolbar/record — the largest cost. The fingerprint block is small but mandatory (US-008 dead-end otherwise). Legacy-mp4 sweep needs privacy sign-off. Deep link and battery remain capability gaps.
- **What assumptions are probably wrong?** That concept-a's mockup handlers can be copied 1:1 (they cannot — Connect-flip and condensed sheet are explicitly superseded by §8). That `recording_path` needs a migration (it does not — always NULL). That Cmd/Ctrl+K assignment is obvious (spec fixes it; swap only if the team objects before build).
- **What should be cut, delayed, simplified?** Cut: recording, Recent-Sessions list, device drawer, Diagnostics. Delay: audio placement, manual-IP, battery, rename wiring. Simplify: keep the mp4 sweep without the recorder probe, keep the schema column, one destination per journey.
- **What would I regret building first?** The sheet without the fingerprint block (recreating the dead end), or the surface before the recording removal lands (parity tests red + privacy copy lying mid-flight).
- **Feasibility score:** 8/10
- **Recommendation:** **build now**, in the §12 order, with §7.4 privacy sign-off and §11 doc updates tracked as explicit follow-ups (not silent drift).
