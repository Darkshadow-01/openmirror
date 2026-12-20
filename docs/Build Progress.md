# OpenMirror Build Progress

## Objective
End-to-end video streaming: Android device → desktop wgpu canvas. Phase 1–5 alignment.

## Phase 2a — Append-only wire protocol extension (#63, 2026-12-20)

- **Protocol types (+ docs):** Rust `protocol::continuity` defines append-only raw frame types `0x06`..`0x0F` (audio, notification/reply, file-transfer header/chunk/resume/hash, capability negotiation, heartbeat, ABR feedback) and strict bounded encode/decode helpers; `ControlEvent::Clipboard` is variant 5 with `CLIPBOARD_TEXT_MAX_BYTES = 262_144` UTF-8 bytes (inclusive, non-empty, strict UTF-8). Existing variants/bytes remain unchanged; `ControlEvent` preflight rejects hostile lengths before bincode/serde allocation. `SESSION_INFO` `0x05`/64-byte name bounds live in `protocol::frame` with `transport::common` re-export.
- **Kotlin mirror + dispatch:** `android-server/.../WireProtocol.kt` mirrors the caps, data types, strict UTF-8, and bounded readers/writers; `SocketServer.kt` dispatches Clipboard variant 5 inside the `controlAuthorized` gate via `parseClipboardEvent` (no content logging) and exposes `onClipboard`. `InjectorProtocol`/tests treat variant 5 as non-injector.
- **Vectors + contract:** `gen_vectors` emits real Rust writer vectors for clipboard, audio, notification, quick reply, file header/chunk/resume/hash, capability negotiation, heartbeat, and ABR; Rust verifies round trips and Kotlin `WireVectorTest` asserts byte-exact encode/decode plus fail-closed bounds. `android_wire_contract.rs` pins Kotlin constants/functions and the trust-gated dispatch; `crypto-vectors.json` copy synced byte-identically. Phase 2 docs, README scope and CHANGELOG baseline corrected.
- **Not in scope (runtime deferred):** QUIC/mDNS/handoff transport, desktop continuity commands/events, desktop clipboard-send UI/runtime, and runtime handling of new frame types.
- **Verification:** `cargo test -p openmirror-core --test phase2_protocol`, `gen_vectors` verify, `android_wire_contract`, full Rust gates run on this ticket; Gradle/JDK unavailable on host — Kotlin unit tests pending.

## Phase 0–1 — Reality Audit, Honest UI & SQLite Settings Authority (2026-12-20)

- **Baseline findings:** Unversioned snapshot (no `.git`, no `Cargo.lock`, no sibling `mirror-clone`). `crates/desktop/tsconfig.json` lacked `"noEmit": true`, leaving 38 stray `.js` files beside `.ts`/`.tsx` sources (removed). Native toolchains (`cargo`, `rustc`, `gradle`, `adb`, `flatpak-builder`, `xcodebuild`) are unavailable in this container; Rust/Gradle/packaging checks remain pending on a local toolchain host.
- **SQLite settings authority (Phase 1):** Removed `.unwrap()` on `SystemTime` in `crates/core/src/storage/settings.rs`; added allowlisted JSON validation (`validate_setting_value`) and fail-safe typed reads (`get_app_settings`). Added `crates/desktop/src/commands/settings.rs` exposing `get_app_settings`, `set_app_setting`, and truthful `get_capabilities` (all `false` on the USB-only build). Registered in `collect_commands!`, synced `bindings.ts` (re-verify via `cargo test export_bindings` on a Rust host) and `ipc.ts`.
- **Single source of truth & honest UI:** Removed zustand `localStorage` persistence from `settingsStore.ts` and `continuityStore.ts`, purged legacy `localStorage` keys on startup, and removed `localStorage` from `IosSetupModal.tsx`. Gated Continuity, Audio, Clipboard sync, Notifications/quick-reply, Drag-and-drop file transfer, and iOS Developer Mode controls on `get_capabilities`. Locked SAS verification switch always-on to match unconditional backend enforcement (`commands/input.rs`). Tightened `tauri-shim.ts` to fail closed on unknown commands. Updated `useContinuityEvents.ts` to register no listeners while backend capabilities are `false`. Updated `ios-app/README.md`, `README.md`, `CHANGELOG.md`, `docs/PHASE_2_LAN_PROTOCOL.md`, and `packaging/windows/dev.openmirror.OpenMirror.yaml` placeholder note.

## Stock-device input injection fix (2026-12-18)

**Finding:** `InputManager.injectInputEvent()` needs signature-level `INJECT_EVENTS`, so the sideloaded app UID cannot inject on stock retail devices (the earlier C3 finding). Shell UID 2000 can: `app_process` launched via ADB injects touch/key/scroll (spike verified: `injectTouch`/`injectKey` return true, tap opened a Settings sub-activity and BACK returned).

**Implementation:** per-deploy shell-UID helper `InjectorMain` (`adb shell CLASSPATH=$(pm path com.openmirror.server | cut -d: -f2) exec app_process / com.openmirror.server.InjectorMain 7101 <32-byte-hex-token>`), held by `SessionState.injector_child`, stale helper killed on deploy and helper killed on `stop_session`. The desktop passes the port/token to `PermissionActivity` → `MirrorService`; `SocketServer` keeps the existing E2E handshake, TOFU trust gate (`controlAuthorized`) and replay/AEAD gate (`decryptGated`), parses variants 0..2 via `InjectorProtocol`, and forwards through `InjectorBridge` over token-authenticated loopback TCP (`127.0.0.1:7101`). `InjectorMain` checks the token constant-time, continues listening across app reconnects, and calls `InputInjector` in shell UID; logs carry no token or control payload. Android 13+ now requests `POST_NOTIFICATIONS` so the SAS Trust notification action can be shown.

**Verification:** `:server-apk:testDebugUnitTest` (incl. `InjectorProtocolTest`), `:server-apk:assembleDebug`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; live stock OnePlus IV2201 (Android 13) probe: app authenticated to helper (`OpenMirrorInput` touched/keyed/scrolled with no exception), touch at the Settings "Mobile network" row started `OplusSimSettingsActivity`, BACK returned to Settings. Residual: rotate remains explicit no-op; loopback IPC is plaintext local token-authenticated (desktop transport stays E2E).

## Track C step 1 — Recording removal (2026-10-10)

Per `design/redesign-spec.md` §7 (single-surface redesign, implementation order §12.1): session recording removed end-to-end — desktop UI (Toolbar record button, REC badge, consent dialog, `aria-live` region), Tauri commands `start_recording`/`stop_recording` + `write_frame_to_recorder` call sites in the USB/WiFi frame readers, `crates/core::recording` (ffmpeg `Recorder`), CLI `openmirror record`. Kept deliberately (§7.4): the legacy `<data>/openmirror/recordings/` retention sweep (`run_retention_sweep` always sweeps files now — no recorder probe), the always-NULL `mirror_sessions.recording_path` column (no migration), and phone-side "Screen Recording" (ReplayKit/MediaProjection) references. Docs 15 + secondary surfaces updated; CHANGELOG Unreleased gains a Removed entry. Historical references in `CHANGELOG.md`/this file left as written.

## Track C steps 2–8 — Concept A single-surface shell (2026-10-11)

**Row:** `design/redesign-spec.md` §12.2–8. Approved direction: **Concept A** (iPhone Mirroring literal, dark) — `design/mockups/concept-a.html` is the visual reference; §8 supersedes the mockup's JS where they differ. Dock control label = **Screenshot** (brand verdict, matching PRD F6.3/toasts/CLI).

**What landed:**
- **Router collapse (§12.2):** `App.tsx` = single `<Surface/>` + Toaster + theme init. Deleted: `Sidebar`, `Topbar`, `Toolbar`, `EmptyState`, `Dashboard` (page), `Onboarding`, `useSession`, every route; `react-router-dom` + `@radix-ui/react-tooltip` removed from `package.json` (zero imports left).
- **New `src/surface/` module:** `Surface` (flow model S0–S10 + overlay router), `Dock` (§1.1 icon-only top dock — status chip (dot+word+timer) · Connect · Screenshot · Clipboard · Settings + secondary tier), `ConnectPopover` (discovery state machine ported unchanged from Dashboard), `SessionMenu` (§2 toolbar→menu map: Disconnect · Android nav cluster · rotate/scale/window-size · security entry), `ClipboardPopover` (§6.1 one-shot preview, 262 144-byte cap, kind-only audit, no persistence), `HintCard` (§3 empty state), `WelcomeOverlay` (S0), `IosGuideOverlay` (§5, exactly 2 entries), `controlsStore` (compare-before-set/reset-on-unmount), `usePopover` (Esc = topmost only), `useShowTip`, `overlayIds`.
- **Settings sheet (§4, 6 sections)** reusing PrivacySettings/SecurityPanel/TrustedDevices; **§4.1 fingerprint block** (encryption status + grouped fingerprint + Verify + **Reject** sharing S4's handler via new `lib/fingerprint.ts` — US-008 dead end closed from the sheet); PairedDeviceRegistry (discovery view), defaultCodec segmented (persisted, honest "negotiation isn't wired" hint), relay = "Year 2" unavailable block (no fake switch), About → Privacy pointer.
- **Contracts:** honest-disabled everywhere (`aria-disabled` + visible reason, never `disabled`; disabled click shows the tip); clipboard pill keys off `!sasVerified` alone (the command gate is unconditional); **Connect pill = cancel in both S3 phases** — forward_port AND handshake, gated on a serial-scoped `frameSeenRef` so stall-retry windows keep "Session menu" + the §1.3 confirm (the reviewer's `state==="connecting"` signal was rejected by the builder — that field never leaves `"connecting"` — and R2's stall-misclassification was fixed with `frameSeen`); F11 guard extended to every portaled overlay via `data-surface-overlay`; `aria-haspopup/expanded/controls` on dock pills; popover focus restore; `clipText` cleared when the popover leaves state (one-shot contract).
- **Contrast:** light `--color-text-secondary` 107 114 128 → 75 85 99 (10px chip/badges = 4.0:1 on `bg-tertiary`, axe-flagged); `hover:opacity-90` → `--color-brand-hover` token — a real hover-state AA failure (0.9 alpha blended label+fill to 3.85:1) found while reproducing an intermittent axe flake; dock focus-visible rule reordered below state rules.

**Review rounds (@code-reviewer ×3 + close-out):** R1 **NEEDS WORK** 17 findings (10🟡/7💭: dead "Dashboard" copy, missing Reject, §4.2 gaps, clipboard dishonest-enable, S3 cancel hole, F11 portal hole, zero S0/guide coverage, clipText leak, aria trio, focus restore + nits) → all fixed (builder also found+fixed the hover-contrast defect itself) → R2 **NEEDS WORK** 4🟡/2💭 (cancel signal misclassified stall-retry as handshake = unconfirmed teardown risk; +2 test gaps) → fixed with `frameSeenRef` + 3 new tests that structurally fail under the old keying → R3 **APPROVE** (1 self-guarded 💭 deferred: STALL_MS hard-code in one test).

**Gates:** `tsc --noEmit` clean · Playwright **125/125** @ `--workers=2` (118 → +6 onboarding → +2 cancel → +1 clipboard-reason; probe specs were scratch, untracked, deleted) · axe green both themes · **no new Tauri commands** (capabilities gained only `allow-set-size`/`allow-start-dragging`) · bindings unchanged.

**Evidence:** `design/shots-trackc/01-surface-idle-dark.png` · `02-session-live-dark.png` · `03-session-menu-dark.png` · `04-settings-sheet-dark.png` (mock-driven, dark theme).

**Step 9 (Playwright rework):** folded incrementally — specs adapted to the new surface during 2–8 (a11y, session-flow, auto-pause, mirror-view, privacy-settings, u2-controls, c3-clipboard) + new `onboarding.spec.ts`; coverage intent preserved (review-verified: every replaced assertion was vacuous before, none weakened). `loop_latency.py` 40 ms threshold pending M52 replug.

**Step 10 (handoffs, 2026-10-11):** four council seats, all NEEDS WORK with bounded findings → one consolidated fix batch (24 items) applied by the shell session:
- `@human-factors-specialist` **7/10** — window-size sub-menu broke the 2-tap contract (inlined as 720p/1080p/Fit chips like Scale), Rotate was dead in every state (reason now inline pre-click: "Soon"/"View-only"), chip timer noise on NO LINK (elapsed gated on `conn==="on"`) + 4 nits deferred (Paused dot distinctness, popover anchor drift, RM hover-lift, window-size value readout — last subsumed by the inline chips).
- `@brand-guardian` **NEEDS WORK** — 1 🔴 iOS-guide wording implying control exists ("control requires the companion app's own setup" → view-only truth) + ~17 one-line copy fixes (sentence case, "Wi-Fi" standard, "SAS"→"code", dead "Dashboard"/"Connect menu" references, title case, typographic ellipsis, Airplay→ScreenShare glyph) + double-success toast dropped.
- `@accessibility-specialist` **8/10** — 1 🔴 paused overlay double live-region (role/aria-live stripped; sr-only announcer stays the single voice) + dark `--color-text-secondary` lifted 148 163 184 → 203 213 225 (4.03:1 → 7.5:1 on tertiary; the menu badges/scale chip had no dark axe scan) + session-menu focus-on-open, welcome-step + "Connecting…" announcements, radio-group arrow-key focus, dead sr-only span. No NVDA/VoiceOver run — conformance claim deferred.
- `@ui-designer` **8/10** — 1 🔴 half-painted tooltip artifact (connect pill's `data-tip` now hidden while an overlay is open; stacking-context trap) + glass material pass (translucent pill/dock/chip fills + inset highlight per concept-a), frame-dock gap `pt-[92px]`, canvas focus ring gated to keyboard modality, sheet close-X collision + scrollable body, pre-frame dead zone labeled "Waiting for the device screen…" + true-idle/light evidence requirement (shots 05-07; earlier 01/02 re-classified as S3 artifacts — auto-connect fired under the mock).

**Gates after the batch:** tsc clean · Playwright **125/125** (pins updated, never weakened — u2 window-size rewritten to the chip UI, onboarding copy pins) · axe green both themes · evidence `design/shots-trackc/05-idle-hint-light.png`, `06-idle-hint-dark.png` (true S1 hint card), `07-session-menu-dark.png` (tooltip artifact gone, Rotate "Soon", inline chips, LIVE 0:01) — real-device shots remain blocked on the M52 replug.

**In flight:** binary frame pipeline (~40 ms Track C item) — `@desktop-app-engineer` implementing per-frame **protocol pull** (custom `frame:` URI scheme + newest-wins `Arc<Mutex<Option<FrameSlot>>>` slot + µs ping emit; feasibility-verified against tauri 2.11.5 sources: Tauri `Channel` rejected — its JS buffers by index and Rust queue is unbounded, so it cannot coalesce; expected host-side saving ~7-9 ms from killing base64 + JSON/eval build + JS atob loop — unmeasured until the M52 replug). E2E encryption untouched (slot holds post-decrypt RGBA only); CSP `connect-src` gains `frame:` + `http://frame.localhost` (Windows).

**Filed debt (in-code TECHNICAL DEBT comments, `Settings.tsx`/`WelcomeOverlay.tsx`):** defaultCodec persisted-but-unconsumed (needs codec round-trip command); Devices registry = discovery view only (needs devices-table commands); session port config (needs a port command); About changelog/licenses (needs bundled assets); S0 flag in localStorage (spec wants SQLite `app_settings` — swap is two functions wide when a command exists).

**Carry-over drift (for the record):** spinner-vs-no-loop RM rule · §1.2 "Recent (last 5)" vs §9 cut · S4 centered · sheet 680px vs mockup 470px · deep link `openmirror://device/<serial>` unimplemented · scale chip lives inside the session menu · iOS QR/App Store listing not invented · HF8 auto-hide yield contract retired · nested confirms `z-[58]` · nested-Radix Escape needs both sheet guard + confirm-level `onKeyDown` (defect class).

## Wave 3 C1 — iOS distribution decision (Option C approved) + C3 feasibility + C4 research (2026-10-09)

**Rows:** §11.3 Wave 3 rows C1 (:434), C3 feasibility-first (user gate), C4 (:441). Wave 3 kicked off with C4 (plan-sanctioned parallel) + C1 brief + C3 feasibility in flight simultaneously.

### C1 — iOS distribution: **Option C APPROVED by user** (2026-10-09)

**Decision:** primary = **App Store, TestFlight-first**; fallback = **AltStore/sideload pre-committed per PRD D3** with explicit triggers — (a) two rejections with no approval path within 30 days of first submission, (b) submission slips >4 weeks past Week 28, (c) policy change blocks ReplayKit→LAN streaming. PRD D3 updated to record the decision (user-approved PRD change). Sideload-as-primary **rejected** (no official US route as of 2026-10; 7-day re-sign/3-app caps on free IDs; fails PRD's own usability DoD for personas C/D/E).

**Basis (@platform-policy-reviewer brief, 6/10 build-now-decision + @competitive-intelligence-researcher C4 cross-check):** no policy blocker for a read-only ReplayKit LAN companion (guideline text verified 2026-10-09; **live precedent: Vysor's App-Store-approved iOS companion since ~2021**, id1577813680 — but zero rejection precedent for the category either → risk unknown, not zero); risks priced: 4.2.3(i) companion-dependency soft risk (Review Notes), 2.3.10 no-AltStore-imagery in store metadata, **name collision** ("OpenMirror – Phone Screen cast" on Play Store by TECH PASTOR + a FR GitHub project — clearance check gates C2 copy; `not legal advice`); M8 re-scope half was already approved at P6.

**Honest inventory finding:** `ios-app/` = 15-file skeleton, **no Xcode project / icons / `PrivacyInfo.xcprivacy`**, `UIBackgroundModes=audio` declared (audio is Year-2 — delete at Phase 7), `NSLocalNetworkUsageDescription` missing, no hosted privacy URL, in-app privacy link missing → **submission impossible until Phase 7** (pre-flight checklist recorded here, executed with the Xcode project where edits can compile-verify — this box has no Swift toolchain, so plist/Swift edits now would be unverifiable).

**User actions (longest-lead first):** ① Apple Developer Program enrollment ($99/yr; org needs D-U-N-S — individual is faster); ② host `docs/Privacy_Policy.md` at a public URL (needed for App Store Connect metadata anyway); ③ name-clearance searches (App Store/USPTO/EUIPO) before any C2 store copy; ④ decision on those results.

**Verification items deferred to decision time (labeled in brief):** live mirroring-app precedent at submission, guideline re-read at submission, EU/JP/BR alt-distribution + CTF status, AltStore Classic current limits, export-compliance mechanics, App Review turnaround. **Handoff open:** whether the desktop decodes iOS WiFi frames E2E (Build Progress tech-debt line "iOS custom frame format deferred to Year 2" vs M7 being Year-1) → `@mobile-engineer`/`@technical-architect` before Phase 7 claims.

### C3 — feasibility verdict (@mobile-engineer, **7/10 — build Direction B, spike before widening**)

- **Direction A (phone→desktop): BLOCKED** on Android 10+ — AOSP `clipboardAccessAllowed()` allows read only for focused-uid/IME/`signature|role` (`READ_CLIPBOARD_IN_BACKGROUND` not grantable when sideloaded); **no foreground-service/mediaProjection exemption** (source-verified), no accessibility branch, listener fires but `getPrimaryClip()` = null; `cmd clipboard` doesn't exist (no `onShellCommand`), `service call clipboard` transaction codes are unstable; scrcpy achieves it only via adb **shell uid** (`READ_CLIPBOARD_IN_BACKGROUND` = shell test access). adb-helper variant (USB-only) deferred as its own spike — WiFi asymmetry = parity trap.
- **Direction B (desktop→phone): FEASIBLE NOW** — AOSP write path allows writes without focus, no permission; append-only `ControlEvent::Clipboard` variant 5 inherits P1 trust gate + replay/epoch gate + audit plumbing; works USB and WiFi; API 33+ `EXTRA_IS_SENSITIVE` suppresses the copy-confirmation bubble (always set — clipboard = password-class). **Building now (background):** `@mobile-app-builder` (wire + both APKs + `send_clipboard` command + vectors/contract tests) → `@frontend-developer` (Toolbar button) → review round (`@code-reviewer` + `@application-security-engineer` [protocol] + `@privacy-engineer` [opt-in/content handling]).
- **⚠️ Injection finding (biggest of the round):** `InputManager.injectInputEvent()` requires `INJECT_EVENTS` = **`protectionLevel="signature"`** — not grantable to a sideloaded APK (AOSP-verified); our `InputInjector` swallows the `SecurityException`. The compat table's "S23 Touch/Keyboard ✅" **cannot hold on a stock sideloaded device without an unrecorded mechanism** (root/platform-sign/Shizuku/adb-shell path) — and the plan's own `getevent` gap admits it. **10-minute on-device spike required (user's S23): tap + `send_keycode(3)` with `logcat` + `getevent` proof.** Gates: U2 nav claims, C3 keycode widening (24/25/26/279 — currently deliberately rejected by whitelist test), the paste button, and the credibility of Year-1 Android control as a whole. **Added to the user's device run (before the full smoke).**
- Nav gap list vs scrcpy recorded: volume/power/notifications-panel/menu keycodes (all one-liners *after* the spike) + rotate = deliberate HF-10 no-op (A/B, not C3); "not real gaps": long-press recents, assistant, edge-swipe Back (existing touch path simulates it).
- **compatibility.md nit (pre-existing):** doc claims minSdk floor 26; `server-apk` is actually minSdk **23** — reconcile in a docs pass.
- Appsec pre-implementation checklist (6 items) captured from the verdict for the review round: zero-content logging, P1-gate coverage of variant 5, trust-boundary warning copy, replay/vector coverage for the new variant, sensitive-clip fail-closed spec for any future A, whitelist re-pricing post-spike.

### C4 — research program (@competitive-intelligence-researcher, **8/10, support-with-changes**)

**Delivered:** `docs/Competitive_Research.md` (269 lines; search-boundary statement, S1–S14 tiered source table, five threads, declared-rubric competitive matrix, "Feeds C1 / Feeds C2" synthesis, handoffs, Reality Check + verdict row) + `docs/README.md` index row. **Review pass** (@code-reviewer, 2026-10-09): **NEEDS WORK (minor) 8/10 → folds applied, PASS.** 15 load-bearing claims live-spot-checked against sources: 13 verified clean (scrcpy repo/release API, #6607/#5823 quotes, HN thread, Vysor listing, pricing pages, CRA/ECGT dates, Apple EU terms, EDPB PDFs incl. the "competitive advantage" quote pulled from the actual guidelines, **license claim confirmed vs NOTICE/LICENSE/Cargo.toml**), plus focus-area PASSes for hypothesis labeling, legal-overreach routing, conventions/footprint (C4's footprint = exactly its 2 claimed files; PRD D3 + this Build Progress section confirmed as downstream orchestrator edits, not C4's), and framework compliance. Fixes folded (exact prescription): ① matrix recompute — TeamViewer 3.85→**3.65** (now ties scrcpy, noted in-row), Splashtop 3.65→**3.45**, Vysor 3.4→**3.45** (all other cells verified reconstructable); ② Vysor "since ~2021" → **2022-02-15** per Apple lookup API (both mentions; de-risking conclusion unaffected — 4.6 years live); ③ S14 cross-ref §5.4→**§7.3**; ④ 💭 line-80 conclusion labeled `(interpretation, medium confidence)`; ⑤ license tense → AGPL scoped to the **planned, not-yet-implemented** `relay-server/` (both mentions); ⑥ AirDroid mid-tier name flagged `unverified — check current` (figure $19.99/yr + $3.49/mo unaffected). Folds applied by assistant as prescribed — mechanical line-edits, no substantive change, no round-2 needed. Headlines: scrcpy 151k stars / v5.0.1 (2026-10-08) alive; structural **session-resilience gap** (auto-reconnect declined as "never been a priority" — #6607) + first-run friction + AV false positives = our openings; **empty pricing band** (one-time cheap-pro = Vysor $40 / CleanShot $35 only); AirDroid's free tier is LAN-only (validates no-cloud-LAN as a gated competitor tier); **license correction: core Apache-2.0, AGPL scoped to `relay-server/` only** (store copy can say it precisely); **CRA Art. 14 reporting already in force 2026-09-11; ECGT green-claims ban since 2026-09-27** (zero environmental language in copy, ever); ship order GitHub Releases (signed) → winget + Homebrew → Microsoft Store → Flathub last (**Flatpak USB sandbox risk**); Apple unified EU terms 2026-10-01 (5% CTC, notarization still required); Setapp Mobile died 2026-02 (alt-distribution volatile). Open/legal-gated: GDPR Art. 27 EU representative + GPSR applicability → counsel, not research.

**Known residuals (this round):** injection spike on user's S23 (top of device run); Apple enrollment + privacy hosting + name clearance (user actions); iOS E2E frame-path question (handoff); C2 blocked on C4 review + name decision; C3 build in flight (sections to fold on completion + review rounds).

## Wave 3 C3 — Android clipboard seed, Direction B (2026-10-09)

**Row:** §11.3 C3 (:440), dep U2 ✓. Scope per the user's kickoff gate ("feasibility-first, then build"): `@mobile-engineer` verdict (7/10, recorded in the Wave 3 section above) → **Direction A BLOCKED** (AOSP clipboard-read gate; scrcpy's path needs shell uid) → built **B only**; nav-keycode widening + `KEYCODE_PASTE` parked on the on-device injection spike.

**Delivered:**
- **Wire:** `ControlEvent::Clipboard(ClipboardEvent{text})` appended as **variant 5** after `Rekey` (0..=4 byte-identical, no renumbering); cap `CLIPBOARD_TEXT_MAX_BYTES = 262_144` UTF-8 bytes, inclusive, enforced identically in Rust/Kotlin×2/TS. Zero new Android permissions (AOSP allows clipboard write without focus/permission).
- **Both APKs:** arm `5 -> { // Clipboard` **inside** the P1 `controlAuthorized` gate; `parseClipboardText` fail-closed (length bounds checked *before* allocation, strict UTF-8 → null, empty rejected); `setPrimaryClip` with unconditional `EXTRA_IS_SENSITIVE` (API-33 constant vs string-literal fallback; API-24 guard only in server-apk, minSdk 23); no clipboard content in any log at any level (exception **class names** only).
- **Desktop:** `send_clipboard(serial, text)` — `require_sas_verified` → `ensure_active_serial` destination guard → `validate_clipboard_text` → wire; audit row kind **`"clipboard"`** (content-free: session/time/type only, gated by the default-off `control_events` opt-in, written only on successful send); registered in both `collect_commands!`; bindings regenerated byte-identical.
- **UI:** Toolbar clipboard control (4th after nav-recents, roving member) — enabled name "Send clipboard text to phone (Android only)"; honest-disabled with reason for iOS ("iPhone mirroring is view-only") and paused ("Session paused"), handler re-checks *before* the OS clipboard is read; zero-dep `navigator.clipboard.readText()` inside the click gesture (**plugin deliberately not added** — unused dep + clipboard-read IPC capability with zero consumers would be speculative surface; fallback = separate appsec item when it lands); 256 KiB client-side guard; fixed-string toasts (success states *that* it was sent, never *what*); content never enters DOM, console (error *names* only on read failure), or audit rows.
- **Vectors:** `clipboard_plaintext_base64` appended (non-ASCII + astral sample pins bytes-vs-chars semantics); all 4 copies byte-identical.

**Review pass:** three concurrent seats on the finished diff, then folds + round-2:
- `@application-security-engineer` **PASS 9/10** — AGENTS five rules clean; replay/epoch traced end-to-end (watermark advances only post-AEAD; forged/replayed frames die at the window); dead legacy companion dispatcher confirmed unreachable (zero call sites, no Clipboard arm); every `send_clipboard` error enumerated → length-only contract **sufficient, keep the payload** (a fixed string would lose the byte count the user needs); zero new deps/capabilities grep-verified. Folds: 🟡1 length-only pin (applied), 🟡2 destination guard (applied after source trace — see F7), 🟡3 delete dead dispatcher **deferred** (pre-existing).
- `@code-reviewer` **NEEDS WORK 7/10 → round-2 PASS 9/10** — no production defects; all 5 round-1 🟡 closed: F1 trust gate now behaviorally pinned (early-exit asserted, not just position), F2 `setClipboardText` call-site count == 2, F3 `validate_clipboard_text` extract + byte-semantics tests (at-cap/cap+1/multibyte), F4 4-copy vector equality in cargo CI, F5 TS cap pin. Round-2 re-derived both builder deviations **by execution** (F1 prescribed regex false-greens server-apk at 172 chars — builder's `[^}]*` formulation required; F5 prescribed `contains(format!)` false Reds on `262_144`) and confirmed all7 folds closed; F7's WiFi-vs-USB serial trace re-checked hop-by-hop (`Dashboard.tsx` single source → `session.rs:218` / `wifi.rs:243`, no reassignment, teardown clears both together).
- `@privacy-engineer` **NEEDS WORK minor 8/10 — no code required** — content containment verified across all 4 layers (audit insert has **no content column**; crash-report paths can't capture `text`; recipients = WebView heap → in-process IPC → AEAD ciphertext → device ClipData only). Folds: 5 disclosure texts applied — `docs/Privacy_Policy.md` (travels-between-devices bullet + audit enumeration), `PrivacySettings.tsx` helper span ("kind and time only, never the clipboard text"), `docs/App_Flow` toolbar line, `docs/Backend_Schema` vocab `+ 'clipboard'` and `text_value … NEVER written` note — parity test **5/5 green**. Verdict on `console.error("clipboard send:", err)`: **keep** (appsec independently concurred after enumerating every reachable error string).
- **Fold round (7 code folds, applied by `@mobile-app-builder` with mutation proofs — each new test deliberately broken to show it fails, then restored md5-verified):** F1 gate-return pin (Rust + both `ClipboardArmTest`s, now 12/arm), F2 writer pin, F3 extract + tests, F4 vector pin, F5 TS-cap pin, F6 length-only pins (command body **and** the F3 validator source — body-only would have gone vacuous), F7 destination guard (conditional: source trace first — USB `session.rs:218`, WiFi `wifi.rs:243`, frontend `session.deviceSerial` one source both transports; clipboard-only scope confirmed correct minimal). Round-2 💭A folded too: pins tightened to `{text`-prefix + `{}` match (the prescribed forms were evadable by `{text:?}` / positional `{}` — both executed by the reviewer).
- **Final gates:** cargo test **155/155 (12 suites)** ✓ · clippy `-D warnings --all-targets` clean ✓ · gradle **95 tests, 0 failures** both APKs (JAVA_HOME=Temurin 17; reviewer hosts have no JDK — Kotlin = local run + Rust-mirror tests + in-memory mutation re-derivation) ✓ · tsc exit 0 ✓ · Playwright **133/133 @ --workers=2** (incl. privacy parity 5/5) ✓ · bindings byte-identical ✓ · vector copies md5-identical ×4 ✓ · all new lines rustfmt-clean ✓.

**Direction-A privacy debt remains OPEN:** any future phone→desktop clipboard must **fail closed** — absent/unreadable `IS_SENSITIVE` counts as sensitive → refuse, not forward — and the background-read platform restrictions stand (prior section, :24/:29). This debt was explicitly *not* consumed by the privacy review.

**Known residuals:**
- **Injection spike on user's S23** (gates nav widening, `KEYCODE_PASTE`, and the compat-table touch/key ✅ claims) — top of the device run.
- **F7 fail-closed windows** (round-2 assessed acceptable): DB-insert failure ⇒ clipboard errors for the session while touch/key work (fix = set `active_serial` outside the DB `match`, 2 lines × 2 paths — own follow-up); the sub-second connect window (`control_sender` before `active_serial`) errors rather than risking wrong-device delivery.
- Round-2 💭C (pre-existing): `send_touch/key/keycode/scroll/rotate` still ignore `_serial` — `ensure_active_serial` is the drop-in; own PR (touches prior-wave files).
- Round-2 💭B: the `PrivacySettings.tsx` clipboard sentence is unpinned by the parity test's phrase list.
- WebKitGTK real-app clipboard-read smoke (validated only via stub; all three outcomes — success/denied/missing — degrade to defined toasts, feature fails soft).
- Pre-existing CI gaps now C3-relevant: Kotlin tests not in CI; `tests/**` in no tsconfig (19 pre-existing type errors in older specs); no `git diff --exit-code` bindings check (F4's vector pin guards the worst case).
- appsec 🟡3 deferred: delete the dead companion `handleControlEvent` dispatcher (pre-existing); privacy 💭4 (pre-33 `IS_SENSITIVE` inert — platform limit, note if compatibility.md gains a clipboard row) and 💭5 (SAS-conditioned pre-read gate — nav parity, deferred); code-reviewer 💭7–9 (navClass triplication, leak-scan name coupling, gate-condition repeat); compat minSdk doc nit (26 vs 23, pre-existing from the feasibility round).

## Wave 2 U4 — OBS capture story (docs-only) (2026-10-09)

**Row:** §11.3 row U4 (dep U3 ✓). Scope confirmed by the user at kickoff: **docs story only** — window-capture main window now; detached video window **deferred** pending the frame-id demux ADR (the ADR itself not drafted — it rides with the deferred window, per the same scope call). Feeds scorecard #8 "OBS-ready capture story" (competitive position). Work delegated: `@technical-writer` (section), `@code-reviewer` (diff).

**Delivered:**
- **`docs/compatibility.md` "OBS / Streaming Capture (U4)"** (between Latency and Testing Your Device; 108 additions, **0 deletions** — existing sections byte-identical): the capture-card replacement story (PRD persona's ~$150 Elgato card → mirror → OBS Window Capture on the `OpenMirror` window), a 5-step Setup citing only shipped behavior — window title + default size from `tauri.conf.json`, U2 **Window size** presets for clean capture dims (labels/`set_size` calls pinned in `u2-controls.spec.ts`), fit-to-device's frame-vs-window aspect nuance, windowed/F11 guidance, toolbar auto-hide 3 s (`SessionView.tsx:189`, pinned in `hf-findings.spec.ts`).
- **Capture-purity scope statement (F4.10):** the guarantee is the **in-app** path — screenshot (`test_screenshot_png_dims_match_frame_dims`, `test_screenshot_dims_chain_nv12_to_png`) and REC (`test_recorder_stdin_receives_annex_b_nal_bytes`) — while **OBS window capture explicitly is not covered** (whole-window: sidebar/topbar, backdrop, persistent status chip + REC badge); crop/region offered as the near-pure guidance option; detached chrome-free window deferred pending frame-id demux ADR.
- **Honesty machinery:** Performance paragraph links the Latency section instead of restating any number (no capture-card hop framing); closing **Pending verification** paragraph states the box has no OBS/Windows — every OBS/compositor statement is guidance pending user verification, and the exact string OBS's Windows picker shows for the `OpenMirror` title is **unverified**. Zero "tested with OBS" claims.
- `docs/README.md` compatibility row extended (U3 phrasing preserved).

**Deferred (recorded, not built):** detached video window + frame-id demux ADR (plan-deferred; scope-confirmed by user); live OBS verification (user's Windows box); crop/region and fullscreen-capture behavior (guidance, untestable here).

**Verification:** docs-only — no cargo/tsc/playwright applicable; writer's claim→evidence table verified every shipped-behavior citation in-tree (title, labels, constants, test names, anchors); reviewer independently re-verified each spot-check (all ✅).

**Review pass:** **@code-reviewer → PASS 8.5/10** — every claim→citation traced clean, honesty vocabulary clean (no restated ms numbers, no OBS claims, correct F4.10 scope heading), 0-deletions collateral confirmed. Folded: 🟡 fit bullet overstated "exact device aspect ratio" for the *window* (window = frame + sidebar/padding chrome per `SessionView.tsx:741-748`; the spec pins bounded `set_size`, not 1:1 exactness) → reworded to frame-region-carries-aspect + `SessionView.tsx` cited for native scale; 💭 "HDMI" was an invented spec detail (PRD says Elgato) → "~$150 Elgato capture card". Accepted as-is: 💭 detached-window gloss (correct-in-spirit, marked deferred), 💭 README row noting `Agent_Framework.md` rides the framework commit (residual ⑥ — bookkeeping at commit time).

**Known residuals:** (a) user's verification list gains: OBS window-capture run on Windows (exact picker title string, crop behavior, fullscreened-element capture) — joins the on-hardware smoke items; (b) detached window + ADR remain deferred (plan); (c) merge-gate residuals unchanged.

## Merge-gate review — all-seat whole-diff pass + folds (2026-10-09)

**Row:** not a plan row — AGENTS.md's pre-merge pass (correctness + security + bloat) over the entire uncommitted diff (Waves 0–2 + QUIC hotfix) before U4, requested by the user ("reviews from all of them till now, then we move ahead").

**Delivered (fold-set, all mechanical, ~30 min):**
- **`build.yml`** top-level `permissions: contents: read` + why-comment (appsec gate 🟡 — mirrors `test.yml`; least-privilege, no job writes to the repo).
- **Phantom-chord key flush** (code-reviewer gate 🟡): when `isUiShortcut(e)` consumes a chord in the window keydown handler, every `forwardedDownRef` entry is now flushed (`up` per latched `key`/`nav` kind, snapshot-then-clear = delete-before-send parity with the U1 flusher) *before* the chord acts — closes the ordering where a letter's `keyup` arrives under a chord formed after its `down` (hold W → press Ctrl → Ctrl+W consumed → phone held a phantom W). Additive only: zero lines changed in either keyup handler (HF-8 yield contract + U1 bubble-order invariants untouched); `session` added to the effect deps. Pin: `session-flow.spec.ts` "Ctrl+W mid-chord releases an already-held W" — honest deviation documented in-test (the literal 3-step repro has no chord keydown to trigger any flush; a second `down('w')` is the auto-repeat stand-in for "Ctrl+W pressed while W held", verified `autoRepeat: true` semantics in playwright-core); **non-vacuous** (fails with the flush disabled).
- **Bloat 🔴 ①–⑤** (@minimal-change-engineer, own prescriptions): `FrameQueue::is_empty()` deleted (0 callers — was a lint payment, replaced with `#[allow(clippy::len_without_is_empty)]` on `len`); 11 zero-external-caller `privacy.rs` items pub→private (each re-grep-verified: not in `commands/mod.rs` re-exports nor `collect_commands!`); `local_display_name` → private (same-module caller only); `compatibility.md` "Reading the status column" paragraph deleted (restated the legend); duplicated battery/loaded-AC numbers → pointer to Power/load context (tabulated numbers + status vocabulary untouched). ~60 code lines + ~180 doc words removed.

**Review pass (three seats in parallel over the whole diff):**
- **@code-reviewer → PASS 9/10** — all prior folds verified in-tree (whitelist, content-box fit, pairing Map, QUIC fix, U3 docs folds, dual bindings byte-identical, HF-8 C1–C6 anchors); cross-wave seams compose (nav rides U1's flusher, QUIC session-info shares `control_seq`, stop-reason vocabulary consistent); gates re-run green (148 tests / clippy / tsc; Playwright skip justified — no TS changes since 125/125). New 🟡 = phantom-chord (folded above); 💭 = `TrustedDevices` activeSerial read at mount (conservative direction — recorded).
- **@application-security-engineer → PASS 9/10** — AGENTS five rules clean over the final state (no plaintext mode, no custom crypto, no private keys in SQLite, opt-in telemetry, no secrets logged — diff-wide log grep); capabilities delta = exactly the two U2 window perms; QUIC fix exactly as approved (repo-wide `install_default` = 2: seam + bench); nonce space unique across session-info/control; Android-control-Year-1 boundary intact. Gate 🟡 = build.yml line (folded above).
- **@minimal-change-engineer → bloat discipline 8/10** — six 🔴 (①–⑤ folded, ⑥ = commit-boundary below); explicitly found already lean: bench seam (only `is_empty` rode along), core's new `pub` surface (every one has a real caller), zero dead state/props/config, no shims left behind, tests share one mock harness. Shrink-later 🟡 recorded (4× audit wrapper in `input.rs`, `send_session_info` vs `send_control_frame` dedup, CHANGELOG Unreleased 4.7k-word trim, `current_serial`/`active_serial` rename, comment-density watch items).
- **Round-2 confirmation (all three folds) → PASS 9.5/10** (@code-reviewer, gates independently re-run: 148/0, clippy clean, tsc clean, both workflow YAMLs parse; Playwright 126/126 taken on the fold agent's report — no UI suspect beyond the covered pin). Flush placement + effect deps confirmed correct, keyup handlers byte-identical; auto-repeat stand-in judged sound (Radix focus-steal is exactly why the assertions are exact); both frontend flags **accepted** — release-before-chord self-heals by construction, F11 second-`up` is benign unmatched-UP (pre-existing doctrine; Android drops an UP for a non-pressed key; the phantom class is DOWN-without-UP, this is the harmless inverse).

**Known residuals (new from this gate):** (i) **commit-boundary (bloat ⑥):** `.opencode/agents/*` (16 modified + 18 new) + `.opencode/commands/` + `docs/Agent_Framework.md` + `AGENTS.md` + `opencode.json` are roster/framework work riding the same tree — **commit separately from the wave diff** when commits happen (AGENTS: one task, one PR). (ii) appsec NEW-1 💭: on *first-ever* TOFU WiFi contact, `send_session_info` reaches the wire before desktop-side SAS verification (bounded: one-shot, LAN, ≤64 B sanitized name, pending-until-trusted guard device-side; pinned peers are post-auth) — move behind the verified gate in a later wave, own PR. (iii) appsec 💭: dormant `key_pairs.bip39_words` private-key-shaped column (0 code references) — one-table-drop migration, own PR; audit `event_timestamp` captured at insert time (cosmetic fidelity); no npm-audit job (dependabot covers npm). (iv) code-reviewer flags on the flush, accepted as scoped: release-before-chord ordering self-heals (entry deleted pre-flush); F11 + held key can emit a second `up` via the canvas untracked-legacy path (unmatched UP = existing tolerance; delete-gate would close it — candidate for the deferred blur/visibilitychange flush PR). (v) shrink-later list above.

## Wave 2 U3 — Measured latency table + bench harness in CI + compatibility.md refresh (2026-10-08)

**Row:** §11.3 row U3 (dep P5 = render-storm fix + metrics throttle, already landed). Work delegated per domain: `@performance-benchmarker` (harness + measurements + CI), `@technical-writer` (docs polish), reviews via `@code-reviewer` + `@application-security-engineer`.

**Delivered:**
- **Zero-dependency bench harness** (median-of-N with p50/p95/min/max, `--quick` mode; criterion rejected — the table is the artifact, no statistical gates): `crates/core/benches/latency.rs` (wire decode, AEAD decrypt+replay guard, composed receive path with an **in-run sub-timer cross-check** proving parts-sum == total, TCP/QUIC loopback as labeled host lower bounds) + `crates/desktop/benches/latency.rs` (gpu_convert with GPU-adapter identity and SKIPPED-without-GPU, rgba_base64, frame_queue push/pop). Payloads are real product `encrypt()` ciphertext (P-frame 32 KiB ≈ 8 Mbps @ 30 fps, keyframe 256 KiB every 30th).
- **`[profile.bench]`** thin LTO + codegen-units 16 (fat LTO made desktop bench builds >15 min; **release profile untouched**).
- **CI**: `test.yml` bench job = core `--quick` only — reviewer's 🔴 showed the desktop step would first-run red (runner images ship no GTK/WebKit; **no CI job has ever compiled `openmirror-desktop`** — verified via runner-image package list + `gh run` logs) → decision (b): core in CI, desktop documented local-only; plus workflow-level `permissions: contents: read` hardening (appsec nit).
- **Seam** (re-exports only, no product behavior): `pub use render::{gpu_convert, DecodedFrame, FrameQueue}` + behavior-free `FrameQueue::is_empty()` (clippy debt paid once `len` went public).
- **`docs/compatibility.md` "Latency (M10 stage measurements)"** — measured tables + four-way status vocabulary (`measured` / `measured (host lower bound)` / `pending device` / `not measured`), power/load-attributed re-runs (both benches self-print AC/battery + loadavg), host-leg arithmetic, reproduce commands, CI-scope paragraph; `docs/README.md` row updated.
- **Headline honest findings:** host receive path ≈ 0.1 ms/frame (far under budget); the **production render path costs ≈ 22.3 ms P50** (gpu_convert 15.763 incl. readback + rgba_base64 6.498) **vs the ≤15 ms USB total target — unachievable on this box regardless of transport** (finding, not regression; gpu_convert = top optimization candidate); base64 = unbudgeted legacy emit path (the plan-tracked frame-pipeline debt, now measured at 6.5 ms).

**Hotfix folded from U3's review round (user-approved, mid-close-out):** **WiFi QUIC connect no longer aborts the process.** @application-security-engineer reproduced the panic with real product code (`cli connect … -t wifi` → rustls "Could not automatically determine the process-level CryptoProvider", exit 101; release `panic = "abort"` → full process abort on every connect since `idevice` landed, 2026-07-13). Fix = seam-local one-liner in `make_client_endpoint` (`ring` `install_default()` — ring is workspace-intended; `let _ =` is correct since a second call must no-op if idevice's aws-lc-rs won the race; the custom `PinnedCertVerifier` uses ring's algorithms explicitly, so pinning is provider-independent) + **the first test that executes the WiFi connect path** (`make_client_endpoint_builds_without_provider_panic`; both reviewers independently reproduced pre-fix fail → post-fix pass) + the U3 bench's now-stale "product doesn't install" comment trued. Review: **@code-reviewer PASS 9/10** (only nit folded: comment wording trued for the idevice-installs-first ordering). Gates: `cargo test --workspace` ✓ · `clippy -D warnings` ✓ · `rustfmt` clean on new lines ✓ · core quick bench ✓.

**Deferred (honest gaps, not silently dropped):** device legs (capture→encode, encode→transport write, real USB/WiFi RTT, H.264 decode) — **pending the user's on-hardware smoke run** (the measured tables are what that run fills in); Tauri emit + WebView draw (needs a live display); timing thresholds in CI (runner noise would train people to ignore CI — the artifact is the printed table); harness determinism work (tried allocator warm-up/normalization — measured, worse, removed).

**Verification:** `cargo test --workspace` ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · core quick + full ✓ · desktop full ✓ · `rustfmt --check` on U3 files ✓ · YAML parse ✓ · composed cross-check reproduces (parts sum == total to ≤0.01 ms across runs and load states) ✓ · battery + loaded-AC re-runs recorded as attributed data points.

**Review pass (all in-scope findings folded):**
- **@code-reviewer → NEEDS WORK 7/10** → folded: 🔴 CI desktop step (above); 🟡 "noisy row" sentence conflated pframe-quick (0.059) and keyframe-full (1.07–1.24) → split with run identity; 🟡 unsourced "~31 minor faults/iteration" → removed (bench collects no fault counters — false precision); 🟡 published ranges don't reproduce on battery / env line missed the dominant variable → `env_line()` extended (power + loadavg), ranges attributed (AC tabulated; battery +51%/+55%/+30–35%, gpu 21.198; loaded-AC gpu 36.673); 🟡 host-leg 22.3-vs-15 arithmetic never stated → "Host-leg arithmetic (finding, not regression)" paragraph + base64 budget-row mapping; 💭 loopback warmup (10 unrecorded), stats() comment vs formula, `.expect("convert")` → skip-on-error. Round-2 confirmation: **PASS 9/10** — all seven findings re-verified against the tree by the reviewer (gates re-run independently); only residue: a docs micro-nit (~6% cross-check phrasing — folded) and the pre-existing dead `push: main` trigger (residual (e)).
- **@application-security-engineer → bench hygiene PASS 9/10** (no key material logged/persisted, no attacker-shaped unwraps, lints intact, CI job = no privilege delta, provider install confined to the bench binary, loopback binds 127.0.0.1). Their QUIC verdict routed as a **separate pre-existing finding** (see Known residuals).
- **Provenance challenge (writer 🟡 → bench re-investigation):** `receive_path_keyframe` ≈ 2.3× its component sum → diagnosed as **allocator/page-state asymmetry, not composition glue** (in-run sub-timers sum to total within 0.01 ms; pframe composed = exact sum as control; identical decrypt code reads 0.179 isolated vs 0.626 composed — decoded frame live across decrypt shifts the buffer cycle; two warm-up/normalization fixes tried, measured, rejected as over-normalization). Composition overhead: zero — the composed row is what the product actually pays.

**Known residuals:** (a) the QUIC CryptoProvider panic is **fixed on this branch** (hotfix above) but **WiFi remains unverified on hardware for this branch** — the S23 "WiFi ✅" matrix row predates the regression window and gets re-proven by the user's on-hardware smoke run (USB + WiFi connect now at least reaches the transport instead of aborting). (b) compat matrix / hardware smoke rows pending user device run (unchanged). (c) Repo-wide `cargo fmt` drift (standing item). (d) Desktop bench is local-only (CI runner lacks GTK — documented, decision (b)). (e) `test.yml` cron-first execution: the `push: branches: [main]` trigger targets a nonexistent branch (pre-existing) — bench job effectively cron-only until a main branch exists.

## Wave 2 U2 — Preset sizes + send_keycode nav + drag-region + modifier guard (2026-10-08)

**Row:** §11.3 Wave 2 table (U2, dep P5). Two plan terms were undefined anywhere in the docs — the user resolved both at kickoff: **"Preset sizes" = window-size presets** (feeds the U4 OBS capture story) and **"modifier guard" = nav/keys semantics guard** (bare Home = system nav, modified Home keeps text semantics).

**Delivered:**
- **`send_keycode` (Rust, `commands/input.rs`):** raw-Android-keycode injection over the existing `ControlEvent::Key` wire — same SAS gate, same active-session guard, same `send_key`-shaped event, same default-off `key` audit row; **whitelist** `matches!(keycode, 3 | 4 | 187)` (HOME/BACK/APP_SWITCH — appsec 🟡1 fold: the device injects unfiltered, so the desktop is the only boundary; a range would reopen POWER/CALL/VOLUME/MEDIA codes no DOM key can reach). No protocol/APK change; registered in both `collect_commands!` lists; bindings regenerated byte-identical (`src/bindings.ts` ≡ `crates/src/bindings.ts`).
- **Nav cluster (Toolbar + SessionView):** Back/Home/Recents buttons lead the controls group (roving `nav-*` first in DOM+keys order), tap = awaited `down`→`up` pair (order guaranteed on the wire; a rejected `down` skips the `up` on purpose — nothing reached the device, nothing to release), honest-disable iOS → "iPhone mirroring is view-only" / paused → "Session paused" (handler re-checks `platform` + `pausedRef` — aria-disabled never blocks a click), failure toast.
- **Home modifier guard (the plan's "fix DOM Home=122 vs Android 3"):** bare `Home` → `send_keycode(3)` (system nav); any of Ctrl/Shift/Alt/Meta held → legacy `send_key("Home")` → Android 122 `MOVE_HOME` (cursor-to-line-start, Shift+Home selection — text editing never ejects to the launcher). `forwardedDownRef` Set→`Map<string,"key"|"nav">` so every up (canvas path **and** the U1 window-level flusher) rides the same command as its down — pairs never straddle the two paths. Pinned: `map_keycode("Home") == 122` unit test.
- **Window-size presets (Toolbar menu + JS API):** Radix dropdown trigger (`data-key="wsize"`, named "Window size") → 720p (1280×720), 1080p (1920×1080), Fit-to-device (1:1) via `getCurrentWindow().setSize(LogicalSize)`; capability `core:window:allow-set-size` only; fit disabled until a live frame with the reason in the **accessible name** (sr-only — CR 🟡2 fold). Fit measures the **viewport content box** (fixed sidebar + padding — invariant under the 150 ms frame morph, no settle wait), not the canvas rect (CR 🔴1 fold: the canvas rect counts centering slack — 664 px of dead width — and raced the transition), clamped 400..8192. Presentation-only: live while paused and on iOS.
- **Drag-region:** `data-tauri-drag-region` + `pl-1.5` on the controls group — the only zone the frozen HF-8 contract lets intercept (left/center strips must keep passing through; content box is right-anchored so `pl` grows the grab strip without moving any control, keeping C2/C6 points valid). Capability `core:window:allow-start-dragging` (appsec 🟡2 fold — without it Tauri blocks `plugin:window|start_dragging` and the whole feature was a runtime no-op; the attribute-only test can't see that).
- **Tests (`@test-automation-engineer`, then round-2 folds):** new `u2-controls.spec.ts` (nav pairs 4/3/187 + iOS/paused honest-disable with anti-vacuity `clickReaches`, bare-vs-modified Home, focus-steal flush on the nav path, presets + fit frame-gate + **bounded chrome** ≤512 (CR 🟡3 — pure 400..8192 bounds can't catch slack) + native→fit flip case, drag-attribute pin, accessible-names + roving-order pins); hf-findings C2 mid-strip anchor moved rotate → cluster's first control (nav now leads — same predicate: "40 px left of the group's leading control").

**Deferred (recorded, not built):** appsec 💭3 blur/visibilitychange flush for held keys (pre-existing class for mapped keys — U2 widens it to system-nav; own PR, desktop-only fix); appsec 💭4 audit kind `"nav"` to distinguish raw injection from DOM-mapped keys (Backend_Schema vocabulary change — low forensic payoff); CR 💭5's moot-by-fix rAF/hidden-window notes; real-Tauri drag smoke (Playwright's plain browser never invokes Tauri's drag handler — attribute pin only, see residuals). All prior-wave deferrals carry over (backend `TouchAction::Cancel → wire` one-liner remains the top follow-up).

**Verification:** `npx tsc --noEmit` ✓ · `cargo test --workspace` green (desktop 35 incl. whitelist + Home-pin + export_bindings) ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · **Playwright full suite `--workers=2` → 125/125** ✓ · new spec at `--repeat-each=10 --workers=2` → **90/90** (post-fold) ✓.

**Review pass (two seats, parallel; all in-scope findings folded):**
- **@code-reviewer → NEEDS WORK (7/10)** — 🔴1 fit-to-device measured the canvas rect (centering slack counted as chrome → 1460×1040 instead of a snug 796×1040; two rAFs land mid-`transition: 150ms` → nondeterministic width) → **folded**: content-box measurement, settle wait deleted; 🟡2 fit reason tooltip-only → sr-only in the accessible name; 🟡3 fit test's bounds can't distinguish slack → chrome ≤512 assertions + native-flip case; 💭6 nav log drops keycode/action → included; 💭7 portal/roving invariant → explicit `contains()` guard; 💭4/5 mooted by the 🔴1 fix. Their verdict on the flagged `handleNav` await: **correct as written** (an up whose down never landed = unmatched event; awaiting serializes wire order). Clean regression checks: HF-8 contract, C2 semantics, roving≡DOM order, pairing invariants, capability minimalism.
- **@application-security-engineer → NEEDS WORK (8/10)** — 🟡1 `1..=512` garbage bound → **exact whitelist {3,4,187}** + negative tests (CALL/VOLUME/POWER/MOVE_HOME) + doc comment; 🟡2 missing `core:window:allow-start-dragging` → added (verified against the build's own ACL manifest — `core:window:default` has no drag permission, so the shipped feature could never drag). **Verified clean:** SAS-before-validation ordering (no pre-auth oracle), `_serial` advisory agreement, modifier guard incl. AltGr/CapsLock/mid-chord (kind latched at keydown, never recomputed), no raw path reachable while paused/iOS/unverified (frontend + backend + tests), flusher delete-first/bubble-order invariants, set-size grant narrowness (local-user-only worst case), drag can't bypass pointer gating. **Deferred by their scoping:** 💭3 (blur flush), 💭4 (audit kind).

**Round-2 re-verification (both seats, after folds): PASS — @code-reviewer 9/10** (live numerics: fit = snug 796×1040 from *both* seeds, idempotent; portal guard behavior-neutral; all five folds confirmed; one non-blocking ask — pin the fit reason in the accessible name — **folded immediately** as a `toHaveText(/waiting for a live frame/)` assertion) and **@application-security-engineer 9/10** (whitelist + capability confirmed in-tree, grep-verified no caller outside 3/4/187, `allow-start-dragging` net-new scope = drag only — maximize-toggle already defaulted; residual = one-time manual Tauri drag smoke).

**Known residuals:** drag-from-toolbar needs a real-Tauri session to observe (on-hardware smoke: grab the controls-cluster padding/gaps → window moves; buttons still click; hidden bar never drags); suite box-capacity sensitivity unchanged (`--workers=2`); `tsconfig` doesn't type-check tests. On-hardware smoke unchanged (user's device run): USB + WiFi video/control/rekey/session-info/export/revoke/privacy-tab/G4 WiFi pause + **U2 nav keys (Back/Home/Recents reach the phone) and toolbar-window drag**; pre-33 trust-receiver check.

## Wave 2 U1 — Human-factors / a11y parity / springs + dialogs (2026-10-08)

**Row:** §11.2 row 6 (U1, Wave 2) — HF findings 1–12 + a11y parity + spring motion per `docs/Mirror_View_Plan.md`. One spec deviation: **HF-8 hover-hold was rejected by `@human-factors-specialist`** (their own verdict — the defect was in the spec); delivered contract is the **toolbar yield** (below).

**Delivered (frontend-only — no Rust/protocol/crypto changes):**
- **HF-1 frozen-frame feedback:** 1 Hz frame watchdog (ref-only heartbeat, no render storm) + in-frame stall overlay — "Connection lost" + ticking seconds while connected, "Connection lost — Reconnecting…" during the epoch-bumped retry loop (`start_raw_session` idempotent, single-flight), "Couldn't reconnect" + **Try again in every stall state** (a connected-but-silent backend can't dead-end); sr-only text-flip announces once per stall, not per retry; fresh frame clears it.
- **HF-4/5 chips:** persistent bottom-left status chip (Live / Reconnecting… / Stalled / Paused + latency, survives toolbar auto-hide) + scale-state chip; **visual-only** (`aria-hidden`) under the single-announcer rule; chip gate `(hasReceivedFrame || stalled)` so Stalled/Reconnecting are reachable past the stall's frame reset.
- **HF-8 toolbar yield contract** (after verdict): container always `pointer-events-none`, only the visible control boxes + `focus-within` take hits; idle-hide wins at 3 s even parked on a control (hover-hold rejected — it made wide-frame device pixels under controls unreachable; D7.3 corner contract ranks above parked-hold). Pinned C1–C6: pass-through fit+integer, yield/no-hold regression guard, re-show ≤150 ms, real-target dialog, wide-frame corner pin ≤3.5 s ±1.5 px, idle-yield while parked.
- **HF-6/12 keyboard + dialogs:** shared `isUiShortcut()` gates the window handler and both canvas key paths (no chord leaks raw keys — Ctrl+W/F11 never reach the device); Ctrl+W `preventDefault`s before the paused check; `window.confirm()` → Radix disconnect dialog (focus trap, Cancel first-tabbable+focused, Escape closes **without** `stop_session`, canvas re-focus on close); F11 element-fullscreens the session root (sidebar excluded) and refuses **entry** while any dialog is open (exit ungated — entry is the trap risk; Radix portals dialogs outside the fullscreen element); Disconnect `aria-label` carries the accelerator.
- **HF-2/3 first-sighting auto-connect + input:** seen-set moved module-scope (no bounce straight back in after disconnect, proven across remount), **Android-platform filter** (iOS first-plug no longer manufactures an ADB-deploy error), live `autoConnectUsb` gate, mid-session guard, connect failures toast, platform passed explicitly (fixes the iOS read-only banner regression); mouse handlers → pointer events with implicit capture + blur/visibilitychange cancel; touch-type filtered from the mouse path.
- **HF-7/10 + a11y F5 honest-disable:** record **start** gated on `captureEnabled` (frame + connected + not paused) — `aria-disabled` + "waiting for a live frame" / "Session paused"; consent dialog never opens over a dead session; start failure toasts; **stop never gated** (local ffmpeg must survive transient reconnects — HF's ruling). Rotate keeps its honest reason.
- **Single-announcer arbitration (a11y F1/F2):** stall overlay lost `role`/`aria-live` (the 1 Hz seconds tick re-announced every second); chip `aria-hidden`; sr-only pause/stall region is canonical + connStatus-blind (retry flips can't re-announce); recording region untouched.
- **a11y F3/F4:** F11 dialog-entry guard (above); REC badge solid `bg-red-600` (white ≈4.5:1 both themes vs the old translucent ≈2.9:1 in light).
- **Motion:** dialog-in 240 ms `cubic-bezier(0.22,1,0.36,1)` scale-property, chip-in 200 ms, press `scale(0.97)`, asymmetric toolbar fade 120/200 ms; REC pulse loop removed (steady dot — WCAG 2.3.3); consolidated `prefers-reduced-motion` house rule in globals.css (entry animations → none, press off, fade allowed, loops banned).
- **HF-11 doc check:** App_Flow :178 (Escape reserved, never forwarded — was wrong), :192 (no spinner/3-attempt cap — unbounded 2 s retry + always-present Try again), :194 (tooltip copy matches code).
- **Tests (`@test-automation-engineer`):** `hf-findings.spec.ts` (HF 1–12 proof incl. yield contract C1–C6 + record honest-disable force-click), chip Stalled/Paused assertions (hf-findings, auto-pause), Cancel focus + "Escape closes the disconnect dialog without stopping" + "F11 does not enter fullscreen while a dialog is open" (session-flow), recording-state axe scans light+dark (a11y), `feedFrame` fallout in 4 frame-gated tests, iOS iOS-banner test rewritten to manual connect (auto-connect is now Android-only by verdict) + never-auto-connect pin.

**Deferred (recorded follow-ups, not built):** HF 🟡4 pre-first-frame grace overlay ("Waiting for frames…" — placeholder kept as accepted signal); HF 🟡6 paused/stalled z-40 overlay vs toolbar z-10 click-through probe in wide-frame modes; a11y F6 chip/iOS-banner narrow-window geometry, F7 toolbar-gradient contrast measurement, F8 fullscreenchange resync assertions, F9 document return-focus policy, F10 reduced-motion coverage (chip-in/press/forced-colors/zoom); AT (NVDA/VoiceOver) transcript — manual task; CR/HF nits: `cancelledRef` write-only, toolbarTimer unmount cleanup, `handleDisconnect` in-flight guard, shortcuts.ts comment overstatement, timing-constants export (`lib/timing.ts`), controls inter-gap pixels, `autoConnectUsb` mid-run toggle, Playwright `retries:1`, plan "spring-based" wording; `touchcancel` binding; suite capacity (below). **Round 2:** backend `TouchAction::Cancel → wire` one-liner (appsec 🟡2 — HF-3's no-stuck-drag guarantee is desktop-only until this lands; own PR) + device-side no-ACTION_UP/CANCEL synthesis on client disconnect (the pair); adb `state === "device"` auto-connect candidate filter (appsec 💭6); stalled-state keyboard gate (appsec 💭7 — product call); Ctrl+W-over-consent dialog stacking (CR 💭, pre-existing); initial connect-success announcement (pre-existing backlog); sr-only stall-flip/role-absence pin (a11y 💭).

**Verification:** `npx tsc --noEmit` ✓ · **Playwright 116/116** (full suite, `--workers=2`, 2.8 m — incl. the round-2 additions: F3-reverse, keyup pairing) ✓ · prior 13-test set **130/130** under `--repeat-each=10 --retries=0` ✓ · targeted re-run of session-flow + auto-pause after round 2: 22/22 ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · `cargo test --workspace` green earlier this wave (no Rust changes since) ✓.

**Review pass (AGENTS.md — three seats, parallel; findings folded in a second round):**
- **@code-reviewer → PASS (9/10, "build now")** — all six round-1 🟡 verified folded exactly as prescribed (chip gate; single announcer incl. confirmation the aria-hidden chip *improves* the announcement contract; `isUiShortcut` deps audited for stale closures — none; Try-again double-retry traced through frontend epoch cleanup **and** backend `ACTIVE_SERIALS`; preventDefault ordering; all 🟡6 tests non-vacuous) + independent re-runs (tsc ✓, 114/114 `--workers=2`, 50/50 stress at `retries=0`). **Folded round 2:** auto-pause `test.setTimeout(45_000)` (30 s default vs ~15 s of frozen-clock frame churn — timed out twice at default workers under load; `--workers=2` claim reproduced exactly) · stale tauri-mock "auto-connect picks it up" comment corrected. **💭 recorded:** Ctrl+W over an open consent stacks a second Radix dialog (pre-existing); initial "mirroring started" never announced (pre-existing a11y backlog).
- **@accessibility-specialist → 8/10** (was 7): F1/F2 closed (code-verified — during a stall exactly one live region mutates; chip latency was never announced pre-fold, nothing lost), F4 closed (white on `bg-red-600` = 4.83:1, recording-state scans both themes run green), F5 closed (asymmetric stop-never-gated design **accepted**), exit-ungated F11 **accepted** as the right refine; paused overlay's `role="status"` **kept in G4 by their verdict** (no churn driver while paused; it is the only voice for "Reconnecting…" during resume — do not move it up). **Folded round 2 (before-release 🟡):** **F3 reverse path** — dialogs opened while fullscreen strand focus on invisible content (Radix portals to `<body>`, outside the fullscreen element); new `openDialogSafely` exits fullscreen first at **all five** openers (Ctrl+W, toolbar Disconnect, record consent, toolbar Security, SAS CTA — they counted three; the security panel has two more) + keyboard/pointer test. **Confirmed deferred:** F6–F10, AT transcript (human), sr-only stall-flip pin 💭.
- **@application-security-engineer → NEEDS WORK (7/10, "build after fixes") — every in-scope finding folded round 2:** 🟡1 **keyup pairing** — the U1 dialog swap moved focus mid-chord (synchronous `window.confirm()` never did), so the canvas keyup never fired and the phone held a phantom Ctrl; fixed with `forwardedDownRef` (tracked at keydown, cleared at keyup) + a window-level keyup flusher that mirrors the canvas guards exactly (bubble order prevents double-send) + pairing test asserting `ControlLeft` `["down","up"]` and no `KeyW` · 🟡3 disconnect dialog now dismissed in `pauseSession` (symmetric with consent) **and** `handleDisconnect` early-returns while `stoppingRef || resumingRef` (kills the pause/resume race → dangling adb forward) · 🟡4 `disconnectingRef` in-flight guard + the single-fire test extended to a real double-click (one `stop_session`) · 💭5 consent closes before the paused guard (no dialog stranded over the paused overlay). **Their verification:** `reason:"user_stop"` honest (backend allowlist + `take()` can't double-write), consent gating solid, auto-connect sound, no secrets logged, no transport/crypto/keys/telemetry touched. **Deferred by their own scoping (own PR — one task one PR):** 🟡2 backend `TouchAction::Cancel → wire` one-liner (wire + Android already plumbed — **until it lands, HF-3's "no stuck drags" guarantee is desktop-side only**), 💭6 adb `state === "device"` candidate filter (needs the field typed through the hook first), 💭7 stalled-state keyboard gate (product decision).

**Known residuals:** suite is box-capacity sensitive — default workers (4) can OOM the auto-pause spec's ~100 full-frame feeds (7.4 GB box; A/B-proven pre-existing, passes at `--workers=2`); config left at defaults (a cap is the user's call). `tsconfig.json` `include: ["src"]` — tests are not type-checked by `npx tsc --noEmit`. On-hardware smoke unchanged (user's device run): USB + WiFi video/control/rekey/session-info/export/revoke/privacy-tab/G4 WiFi pause; pre-33 trust-receiver check.

## Wave 1 close-out — G0–G4 follow-ups + privacy trio (2026-10-07)

**Row:** §11 gate — clear every remaining G0–G4 follow-up/decision before Wave 2 (user: "fix and resolve the remaining ones first"; all six close-out questions answered ①–⑥). Split into two tracks: `android-server/**` (background agents) and `crates/** + docs/**` (inline).

**Delivered:**
- **① Replay/rekey (F4①–④), both APKs + core:**
  - **server-apk:** `isControlReplay` now expires previous-epoch keys on the first current-epoch frame (a forged old-epoch frame could ride `prevControlKey` until the next rekey); `resetReplayWindow()` tied to handshake key-install in `performHandshake` (a new session can't be blocked by the dead session's window). Residual recorded: `handleRekey` doesn't validate `newEpoch > epoch` — pre-existing, now fail-closed by the gate.
  - **companion-apk:** new `ControlReplayWindow` (reject epoch < window, same-epoch seq ≤ window, advance only post-AEAD, reset at handshake) — the WiFi control path had **no replay protection at all**.
  - **core:** `record_tx_frame()`'s `true` return is no longer discarded — both TX sites in `common.rs` set `ks.rekeying = true`, so `prepare_rekey` actually fires at `REKEY_THRESHOLD` (rekey never triggered → control would desync past the threshold); `key_state.rs` gains a `force_tx_count` test hook + async threshold test.
  - **Joint-review flag:** the two windows may diverge on edge semantics (server expires prev-keys on first current-epoch frame; companion implements spec (a)–(d)) — appsec must check both.
- **② APK fixes (F1 / F5 / Key-arm):** server-apk trust receiver now requires signature permission `com.openmirror.server.permission.TRUST` + `MirrorService` `exported="false"` (any app could broadcast a spoofed Trust action); companion BC crypto rewritten in **both** directions — the encrypt path was equally broken (`OutputLengthException` for non-64 B multiples), the hand-rolled Poly1305 is deleted, `ct‖tag` flows through one `doFinal`, pinned by RFC 8439 vectors; Key-arm bincode exact widths restored.
- **③ G2 revoke UX:** Radix confirm dialog (focus trap, Esc) on every revoke; the live session's peer additionally gets **Revoke & disconnect** — new `active_session_serial` command reads `SessionState.active_serial`, disconnect passes `reason: "user_stop"`; Dashboard device cards' **Forget** item now wired to trust-revoke (`onForget` was never passed — the button didn't exist).
- **④ Privacy trio (G3 out-of-row, now built):** `control_events` audit is default-off — 4 input commands (`send_touch/key/scroll/rotate`) gained `State<Arc<DatabaseState>>` and record `record_control_event` rows gated by a cached `AtomicBool` (O(1) per event, insert failure logs and never breaks input); crash reporter is double-gated (feature **and** SQLite consent, read at startup via new `Database::open_read_only`, fail-safe OFF); consent flags moved off the renderer — `controlEventsLogging` deleted from zustand/localStorage, 4 new commands over SQLite `app_settings` with the cache seeded in `init()`.
- **Session-audit honesty (G4-a debt):** `update_session_end_fallback` **merged into** `update_session_end(id, ts, bytes, frames, reason)` — identical SQL once both carried stats+reason, one `ended_at IS NULL` guard; vocabulary `user_stop` / `auto_pause` / `connection_lost` / `sas_rejected`; USB + WiFi readers bump shared `session_bytes`/`session_frames` atomics; `MirrorSession::starting()` for the start edge; `SessionView` wires Disconnect → recording finalize + `user_stop`, auto-pause → `auto_pause` (manual-disconnect recording debt closed too).
- **Small correctness:** `TrustedPeers` missing store → empty (was error); retention sweep matches `.mp4` case-insensitively + pure `resolve_recording_path` (`.MP4` never swept); `commands/recording.rs` creates the dir for bare names only; CLI `sessions export` opens the DB **read-only** (never creates/migrates).
- **⑥ Docs + copy:** PRD **F3.7** + App_Flow name-frame line (`SESSION_INFO`/0x05, sanitized ≤64 B, post-handshake, "In use by \<name\>"); both APKs' notification copy aligned on the canonical **"In use by \<name\>"** phrase (companion's name line dropped the `Connected — ` prefix; server's title already carried the phrase); App_Flow Settings screen now lists **Privacy** with the real Security/Privacy content (was stale: no Privacy tab, history controls under Security); Backend_Schema documents the `disconnect_reason` vocabulary, `control_events` opt-in mechanics (real label, cached flag, seconds not ms), and the absent-until-set `crash_reporting_enabled` key; Privacy_Policy + in-app copy disclose both opt-ins (parity test green).
- **Test repairs:** the 2 long-standing session-flow failures — empty-state test ran with no `__TAURI_INTERNALS__` (asserted against the ADB-error screen) → new `noDevices` mock seed; security-panel test clicked an arbitrary svg button on a sessionless page → real `openMirrorSession` + `button[title="Security"]` + Escape. Radix switch `data-state` is `checked`/`unchecked`, not `on`/`off`.

**Deferred (⑤ — recorded, not built):** device revoke frame (protocol change → TRD/wire + both APKs); typed-bindings sweep (rename pass across TS); `frame_type` into AAD (would break wire compat with shipped APKs); hostname-as-alias (device alias cosmetic). **Devices-registry orphan prune → wontfix by design** (supersedes the earlier plan): `clear_all_sessions` explicitly promises paired devices are not affected, and age-pruning childless devices would wipe the registry after a clear + sweep; growth is bounded by the real device count.

**Verification:** `cargo test --workspace` all green (50 core / 33 desktop / wire contract 1) ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · `tsc --noEmit` clean (pre-existing TS6133 fixed) ✓ · Playwright **93/93** (full suite; both old session-flow failures closed) ✓ · gradle `server-apk` **34/34** + `companion-apk` **35/35** (incl. new trust-receiver contract tests) ✓ · `src/bindings.ts` ≡ `crates/src/bindings.ts` byte-identical ✓.

**Review pass (AGENTS.md: `@code-reviewer` + `@application-security-engineer` + `@privacy-engineer`, parallel — findings folded):**
- **@code-reviewer → PASS**, no blockers (7 🟡 / 8 💭). Folded: `stop_session` ABBA lock-order (take `current_session_id`, drop guard, then `db`); control-event INSERT moved off the input await path (detached task) + audit honesty (only actually-sent events, no `Move`/`Cancel`/`Up`-without-start rows); `busy_timeout(5s)` on both SQLite opens; crash-report `--features` check+test added to CI; reason allowlist; stale localStorage key stripped at store-merge. **Deferred (recorded):** `starting()` hardcodes `platform='android'` (pass a platform param when M7 iOS sessions become reachable); `trust()` rejects space-containing names (mDNS conflict labels un-pinnable — G2's deliberate fail-closed).
- **@application-security-engineer → 1 🔴, folded immediately:** companion trust receiver was unprotected on API 26–32 (see Security entry below) — signature permission + `CompanionApkSources`/`TrustReceiverContractTest` (7 cases) + accept-time key/window clear in `handleHandshakeStream`. **Joint replay-window verdict: the B1/B2 divergence is SAFE AS-IS — do not align** (server's prev-key expiry on first current-epoch frame and companion's spec (a)–(d) window both reject every cross-epoch replay; aligning would churn shipped semantics). Rekey: `REKEY_THRESHOLD` counts control frames only — wiring video in would break in-flight video AEAD (desktop video RX has no epoch grace); comment corrected. **Deferred:** server-apk registration-time `checkSelfPermission` squatting hardening; Kotlin test suites still not in CI (gradle jobs absent from workflows); session-info vs handshake-install ordering race on QUIC (guard: name pending-until-trusted).
- **@privacy-engineer → NEEDS WORK, folded:** the absolute "no telemetry" claim is now scoped to disclose the optional crash reporter and its exact report contents (hostname/OS/stack/libs) in both the policy doc and in-app copy (🔒 pinned phrases preserved + `off by default` / `next launch` added to the parity test); crash revocation unbinds the live client immediately; `SENTRY_DSN` runtime-env fallback documented honestly; consent-timing copy now distinguishes on=next-launch / off=immediate.

**Known residuals (on-hardware smoke is the user's device run):** USB + WiFi video/control/rekey/session-info/export/revoke/privacy-tab/G4 WiFi pause; pre-33 trust-receiver check; Dashboard unconditional auto-connect; WiFi `tryConnect` error-loop (`start_raw_session` port 7100 for all kinds); G2⑦ static write lock (record only); `handleRekey` epoch validation (recorded residual, now fail-closed); companion handshake-install ordering race (recorded above). **Pre-existing, untouched:** `cargo fmt --check` fails repo-wide under rustfmt 1.9.0-stable (diffs in files this branch never modified, e.g. `usbmuxd.rs`, `gpu_convert.rs`) — a repo-wide reformat would drown this diff; needs its own formatting PR.

## Wave 1 G4 — Inactivity auto-pause, opt-in (2026-10-07)

**Row:** §11 G4 (deps G1 ✓; council conflict: security wanted default-on, HF's live-window promise + persona E opt-in won → **default off**).

**Delivered:**
- **Setting:** `app_settings.auto_pause_minutes` ∈ {0=Off, 1, 5, 15}, default **0** (council), new `get_auto_pause_minutes` / `set_auto_pause_minutes` commands — validated; corrupt → Off + `tracing::warn` (a session-disrupting feature must never self-activate, but a silently disarmed one must not hide; the Settings select truthfully shows Off). Security tab select with `aria-describedby` help that discloses what actually happens (streaming stops here, phone keeps its own indicator, reconnect can take a moment, SAS re-verify once for USB / trusted WiFi auto).
- **Pause is a real session end:** idle = no mouse/pointer/key/wheel activity in the mirror window for N minutes, armed only after frame 1 (a mid-connect fire can't tear down the retry loop). Then: consent dialog dismissed → active recording finalized first (mp4 closed, recorder cleared so the G3 file sweep isn't blocked) → `stop_session` (reader aborted, control sender cleared, G1 audit row closed). Full-frame `bg-black/85` scrim inside the device frame (z-40 — must paint over the SAS overlay during resume) with three honest states: Paused / Reconnecting… / Couldn't reconnect + Try again; persistent sr-only `role="status"` text-flip announces both transitions (mount/unmount announcements are unreliable — the file's own P4 pattern). Input guards sit at the invoke boundary (touch/key/wheel/rotate/record) plus Ctrl-W gated while paused; the triggering activity is swallowed, never forwarded.
- **WiFi teardown fix (security-reviewer T1, pre-existing gap made load-bearing):** the WiFi reader handle was spawned and discarded, so `stop_session` could never abort it — pause/disconnect left the QUIC session decoding frames behind the scrim and resume stacked a second session on the live first. Handle now captured (`tokio::spawn`, mirroring `session.rs:213`) and stored in `state.reader_task`; with `control_sender` cleared and `connect_wifi`'s local Arc dropped, no transport holder remains — and `stop_session` now `take()`s the WiFi sender and calls `disconnect()` first, so the device observes an explicit CONNECTION_CLOSE immediately instead of waiting out its idle timeout; all three post-sender `connect_wifi` failure paths (feed_nal, first-frame error, first-frame timeout) clear the sender and close the transport too.
- **Resume is single-flight and honest:** `resumingRef` set synchronously (a pointerdown+click+mousemove burst produces exactly one reconnect — tested); USB uses the new forward-only **`establish_forward`** command (the device service survived the pause — only the adb forward was removed, so no force-stop and no screen-consent re-prompt on the phone), WiFi re-runs `connect_wifi`; `sasVerified` demotes with the backend reset (no lying verified badge), the stale frame drops before the reveal (no frozen paint between overlays), the canvas takes focus back, and the idle clock re-arms structurally (`hasReceivedFrame` is a timer dep; `arm()` unconditional in the activity listener).
- **Tests:** Rust validation/parse (absent/in-set/corrupt/out-of-set). Frozen-clock Playwright (`pauseAt`): pause at 61 s + `stop_session` + open consent dismissed + synchronous 22-event burst at the canvas → exactly one `establish_forward`, `forward_port` count unchanged vs dashboard baseline, no `send_key`/`send_touch`; **second idle window pauses again** (re-arm regression); default-off 30-min idle → nothing. Settings persistence tests; axe scan of the paused overlay (clock installed **without** `pauseAt` — a frozen clock hangs axe's in-page `analyze()`).

**Review pass (AGENTS.md):** `@code-reviewer` initial **2🔴 6🟡 4💭** → all folded (resume re-entrancy, truthful device-behavior copy + forward-only code fix, clock re-arm, persistent live region, connected-state gate, prev-value revert, audit-debt note, App_Flow rows, rotate guard, test-comment, `aria-describedby`) → re-review **PASS / ship** with 3 new 🟡 also folded (wrong "re-verifies" comment + missing SAS re-verify disclosure, paused-overlay z-order over SAS, record-toggle stale-consent guard). `@security-reviewer` **6/10 needs-work** — T1 WiFi scrim 🔴 (fixed above), T2 clock disarm, T3 consent race, T4 SAS desync, T5 double-resume, T6 silent corrupt — all folded; its default-on fight is **recorded, not smoothed** (residual risk stated: default-off installs get no capture protection). `@human-factors-specialist` **6/10 needs-work** — HF-1 single-flight, HF-2 re-arm, HF-3 Reconnecting/failure states, HF-4 frozen-flash, HF-5 focus return, HF-6 persistent region, HF-7 described-by — all folded; design verdict "opt-in + full-frame scrim resolves my objection" (keep any-activity resume; conflict with security's deliberate-resume preference recorded). `@application-security-engineer` on the transport fold **8/10 accept** — 0 blockers, Arc trace verified to zero holders, no test-before-merge required (3-line handle-tracking mirrors the USB path); follow-ups named below. **Final round (target 9 on all seats):** both appsec 🟡 implemented (explicit `disconnect()`/CONNECTION_CLOSE in `stop_session`; all three post-sender `connect_wifi` failure paths clear + close), security F1 pause/resume interleave gated by `stoppingRef` (proved by a delayed-stop interleave test), resume-failure overlay branch test (mock `failForward`), shared connection-overlay hint made honest for the post-resume state, stale "device stops capture" comment corrected, paused-overlay screenshots captured (`docs/screenshots/auto-pause-overlay-{dark,light}.png`), debt bullets below synced — **re-scored: `@code-reviewer` 10/10 ship (rose after the `install`→`pauseAt` clock-race fix at all 5 spec sites — 40/40 auto-pause under `--retries=0`, was 4 failed / 36; 53/53 full set) · `@security-reviewer` 9/10 accept (10 withheld solely for the hardware smoke) · `@human-factors-specialist` 9/10 accept · `@application-security-engineer` 9/10 accept**; conflicts (default-on, any-activity resume, phone-keeps-capture during pause) stay recorded, unsmoothed.

**Verification:** `cargo test --workspace` **42 core / 32 desktop** ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · `tsc --noEmit` only pre-existing TS6133 `SessionView.tsx:222` ✓ · Playwright a11y+security+flows+mirror-view+render-storm **51/51** ✓ · bindings byte-identical both copies ✓.

**Known debt / follow-ups (reported, not built):** *(the NULL-stats/`disconnect_reason` and manual-disconnect-recording items were both **closed by the Wave 1 close-out** above — merged `update_session_end` with stats+reason, and disconnect now finalizes an active recording first.)* **QUIC teardown/close has no automated fixture** (core is client-only; `rcgen` declared-but-unused) — the fixture becomes required only if close is ever *claimed* as automated coverage, if handshake/rekey/close **protocol** semantics change, or if device-side close-handling becomes load-bearing; **on-hardware WiFi pause smoke has no automated substitute** — must prove: frames/bitrate stop, device observes CONNECTION_CLOSE ≤1 s (not idle timeout), resume <30 s, resume >30 s, failed resume doesn't stack sessions.

## Wave 1 G3 — Retention/deletion clocks + Privacy settings + privacy policy (2026-10-07)

**Row:** §11 G3 (deps P2, P6 ✓). Scorecard Privacy items: retention/deletion clocks for sessions/recordings/logs, privacy policy text, Privacy settings section.

**Delivered:**
- **Retention clock — sessions:** `Database::prune_sessions(cutoff)` / `clear_all_sessions()` delete parent rows with their `control_events`/`notifications` children in one transaction (FKs are ON in bundled SQLite — children-first, or pruning breaks the moment the §11-2 `control_events` feature ships). Pinned: strict-before boundary cutoff, honest counts, session-less device notifications survive.
- **Retention clock — recordings:** bare frontend filenames (`openmirror-<serial>-<ts>.mp4`) used to land in the **process CWD** (pre-existing wart) — `resolve_recording_path` now puts them in `<data>/openmirror/recordings/` (created on demand); explicit paths pass through untouched and are never swept. `sweep_recordings` is fail-safe: unknown mtime / missing dir → keep, directories skipped, per-file delete errors log-and-continue (one locked file can't disable retention).
- **Retention clock — logs:** verified stdout-only (`tracing_subscriber::fmt`) — no log files exist to sweep; stated in the policy.
- **Enforcement:** startup (inside the DB-init background task — never delays mirror startup), hourly (`interval_at` + `MissedTickBehavior::Skip`), immediately on setting change; `0` = Forever skips both halves; an open recorder skips only the file half (stalled-writer safety).
- **Config:** `app_settings` key `retention_days`, default **30 days** (decision — the PRD specifies no number), allowed {0,7,30,90}; parse fail-safe: absent → default, present-but-corrupt → **0/forever** — a garbage value must never be the reason data is deleted.
- **Commands:** `get_retention_days`, `set_retention_days` (validated + immediate sweep), `clear_session_history` (`u32` — `usize` is BigInt-forbidden in TS bindings, caught by the `export_bindings` test).
- **UI:** Privacy tab — labeled retention select (in-flight disabled, "Unavailable" load-failure state), shortening-window disclosure, Clear history → Radix confirm (irreversible, unlike G2's reversible revoke — deliberate asymmetry), `role="status"` deleted count, policy text; recording-consent dialog now discloses retention; axe-scanned (privacy tab + open dialog, light + dark).
- **Policy:** `docs/Privacy_Policy.md` (storage inventory incl. screenshots / `~/.openmirror/known_hosts` / devices registry, corrected delete-everything recipe paths, mDNS disclosure) + in-app mirror, drift guarded by a doc↔UI parity test.

**Review pass:** `@code-reviewer` 8/10 (0 blockers, 8🟡, 7💭) + `@privacy-reviewer` 8/10 (2🔴, 6🟡) — **all 🔴/🟡 folded**: fail-safe parser direction, policy deletion-recipe paths, per-file sweep tolerance + non-file skip, active-recorder skip, child-row deletes (FK/orphan trap for the future `control_events` wave), doc↔JSX drift + parity test, dialog axe/Escape coverage, orchestration test (`run_retention_sweep` takes dir + recording state so tests use a tempdir), in-flight select guard, `MissedTickBehavior::Skip`, startup sweep off the critical path, consent-dialog copy. Reported-not-fixed (💭): legacy pre-G3 recordings in old CWDs stay unmanaged; case-sensitive `.mp4` match (frontend always writes lowercase); `resolve` creates the real dir as a test side effect.

**Verification:** `cargo test --workspace` **42 core / 31 desktop** ✓ · `cargo clippy --workspace --all-targets -- -D warnings` ✓ · `tsc --noEmit` only pre-existing TS6133 `SessionView.tsx:199` ✓ · Playwright a11y+security+flows **35/35** ✓ (privacy tab light/dark, confirm dialog open light/dark, retention/cancel/Escape/confirm/policy/parity flows) · bindings byte-identical in both copies ✓.

**Out of row (scorecard items reported, not built):** ~~`control_events` default-off opt-in, crash-reporter gate, consent-UI localStorage→SQLite single-source~~ — **all three built by the Wave 1 close-out above.**

## Wave 1 G2 — Desktop revoke-trust UI (2026-10-07)

**Scope (user-approved §11 row)**: core `TrustedPeers` had `list`/`remove` but no Tauri command and no UI. Depends on P1 (trust store) + G1 (same verify/session path).

### Commands (`crates/desktop/src/commands/trust.rs`)
- `list_trusted_peers` → serials from `~/.openmirror/trusted_peers`, sorted for stable UI order; `revoke_trusted_peer(serial)` → core `remove` (idempotent for unknown serials) + `tracing::info` audit line.
- Revoking the **currently connected** peer also clears the cached `peer_pubkey` in `SessionState`, so a re-verify from the still-open SecurityPanel can't silently re-pin the just-revoked key (fail-closed: verify marks SAS verified only; the next connect re-pins after a fresh SAS check).
- Registered in both `collect_commands!` lists (runtime + export test). Revocation is future-connections only — an active session is not torn down (documented in the command header + component; mid-session disconnect on revoke = follow-up decision).

### UI (`components/TrustedDevices.tsx` → Settings → Security)
- "Trusted devices" list: loading / empty / error states, per-row serial (mono) + Revoke button using DeviceCard's destructive red tokens; `aria-label` includes the serial (axe `button-name` clean, WCAG label-in-name satisfied — visible "Revoke" ⊂ accessible name).
- Revoking affects future connections only: next WiFi connect fails the `wifi.rs` auto-trust gate → full SAS verify → re-pin on confirmation.

### Bindings tooling fix (surfaced by G2's regeneration)
- `export_bindings` chose `../../src/bindings.ts` (repo root) *or* `../src/bindings.ts` (crates/) by directory existence — only one of the two **tracked** copies ever got updated, so they drifted (neither is imported by the frontend today). Now exports to every path whose directory exists (both, in a normal checkout).

### Tests
- Playwright `security.spec.ts` "Trust Management": seeded list visible → Revoke click → empty state + `revoke_trusted_peer(serial)` call assertion. Mock (`tauri-mock.ts`) gained explicit `list_trusted_peers` / `revoke_trusted_peer` cases + `trustedPeers` seed (default arm returns `{}`, which the component guards against).
- New axe scan of `/settings?section=security` in `a11y.spec.ts`.
- Core `remove`/`list` coverage pre-exists (`security_tests.rs` + module tests); commands are pass-through over tested core — no State-bound command unit tests (existing project pattern).

### Review pass (AGENTS.md: `@code-reviewer` + `@application-security-engineer`, parallel)
- **Verdicts (unsmoothed)**: `@code-reviewer` **approve-with-fixes, 9/10** — "smallest correct implementation"; `@application-security-engineer` **approve-with-fixes, 8/10** — 0 blockers, fail-closed claim verified end-to-end (`is_trusted` has exactly one runtime caller; `remove` is injection-safe: serial never becomes a path component and `save()` re-serializes stored keys only).
- **Folded into G2**: ① focus-visible ring on Revoke (WCAG 2.4.7 — `outline-none` had left the only destructive control with invisible keyboard focus; axe has no rule for this, which is why the green scan missed it); ② error/empty-state gating (a failed list could render *both* "error" and "No trusted devices yet." — the dangerous lie on a security screen; empty copy now gated on `!error`, errors keep the last known list, revoke is optimistically removed locally); ③ in-flight `disabled` on Revoke; ④ lock-order fix — `revoke_from_store` now takes `current_serial` **first** and holds it across the file mutation + cached-key clear, matching `verify_fingerprint`'s edition-2021 guard scope so a concurrent verify can't resurrect the pin between the write and the clear (was: file mutated *before* the lock, and the `[trust] revoked` audit line could record a revocation that lost the race); ⑤ `wifi.rs` stores `current_serial`/`peer_pubkey` *before* the auto-trust check (an overlapping revoke now serializes cleanly instead of landing between check and store); ⑥ the conditional clear extracted as `clear_cached_peer_if_current` + 2 unit tests (appsec's "the one piece of new logic is untested"); ⑦ **core trust-store round-trip** (appsec 🟡-1): `TrustedPeers::trust()` rejects names the `name hexkey` format can't round-trip (space/newline/control/empty/overlong — mDNS conflict names like `NsdChat (1)` hit this) via new `CryptoError::InvalidPeerName`, before insert, + round-trip test incl. UTF-8 and mDNS full names; ⑧ dark-theme axe scan of the security tab (suite claims both themes; the new `dark:` reds were the only unscanned new surface).
- **Conflict reported, not smoothed**: confirm-dialog-before-revoke — appsec 🟡-4 wants a Radix confirm; code-reviewer accepted the disclosed no-confirm decision (reversible via re-verify, owner-only, fail-closed). In-flight disable landed; dialog = user gate.
- **Reported as follow-ups (user gate)**: ① DeviceCard's dead `onForget` prop (never passed by Dashboard) — wiring needs a product decision (discovery cache vs trust revoke vs both); ② mid-session revoke doesn't end the active stream (surface row state or offer "Revoke & disconnect"); ③ device-side trust not revoked by desktop revoke (needs a new control frame — correctly out of G2's row, but "revoke" shouldn't be read as bidirectional); ④ `load()` swallows IO errors → "empty" can't distinguish unreadable store (fail-closed gate, lying empty state); ⑤ runtime debug export still writes only one bindings path (the dual-path export lives in the test; drift repair depends on `cargo test` running); ⑥ raw `invoke` vs the generated typed bindings (whole-app pattern); ⑦ static trust-store write lock only if a second writer appears (revoke⇄verify now serialized via `SessionState`).

### Verification
- `cargo test --workspace` ✓ (**38** core lib tests — +1 trust round-trip; **28** desktop lib tests — +2 revoke-clear; gen_vectors verify ✓; android_wire_contract G0/G1 pins ✓); `cargo clippy --workspace --all-targets -- -D warnings` ✓
- `npx tsc --noEmit` ✓ (only pre-existing TS6133 `SessionView.tsx:199`)
- Playwright `a11y.spec.ts` + `security.spec.ts` **27/27 ✓** — incl. functional revoke flow, security-tab axe scan light **and** dark

## Wave 1 G1 — "In use by <name>" + session audit history (2026-10-07)

**Scope (user-approved §11 row)**: device-side indicator naming the desktop + session audit history (local SQLite, US-010). Depends on P1 + G0.

### (a) Session-info frame — desktop display name on the wire
- New desktop→device envelope frame `frame_type 0x05 SESSION_INFO` (`SESSION_INFO_FRAME_TYPE` in `transport/common.rs`): **same key, nonce space (control seq + stream 2), AAD, and envelope layout as control frames** — only the type byte differs, so both APKs parse it with the existing control-envelope parser (`parseControlWire(frameData, frameType)` gained a defaulted type param).
- `local_display_name()`: machine hostname (`hostname = "0.4.2`, already in Cargo.lock) → control-char sanitize → truncate to ≤64 bytes **at a char boundary** → fallback `"OpenMirror Desktop"`; pure `display_name_from` split out for unit tests.
- Auto-sent once, post-handshake, from both transports: `ControlWriter::send_session_info` (USB, `encrypted_stream.rs::connect`) and `QuicTransport::connect` (WiFi) — both consume the **same control-stream seq counter**, so the device's replay window stays monotonic. Old peers ignore unknown frame types (server-apk else-arm, companion `parseControlWire` null, iOS `default: print`).

### (b) Device-side "in use by <name>" — both APKs, post-TOFU only
- `handleSessionInfoFrame` (both APKs): parse type 0x05 → decrypt → strict `parseSessionInfoName` (strict UTF-8 REPORT, 1..64 bytes, no ISO-control, non-blank) → if `controlAuthorized` → `onSessionInfo` callback, else defer in `pendingSessionName` (flushed by `trustCurrentDesktop()` on the Trust tap).
- server-apk `handleControlFrame`/`handleSessionInfoFrame` share `decryptGated`: one replay window (epoch/seq), advancing **only after AEAD verification** — session-info consumes the control seq space correctly.
- Notifications: server-apk title `OpenMirror — In use by <name>` while trusted, name cleared + base notification on disconnect; companion `In use by <name>` (canonical phrase, `Connected — ` prefix dropped by the close-out's notification-copy alignment), cleared on disconnect, name included in the Trust-tap re-notify (ordering documented in code).
- **Relabeled-frame hardening (review finding)**: `frame_type` is the one envelope byte *not* covered by the AAD (pre-existing property). Direction A (0x03→0x05): bincode's NUL-padded variant tag is ISO-control → `parseSessionInfoName` rejects every real control payload. Direction B (0x05→0x03): first-4-name-bytes LE variant can never land in **0..=5** (C3 added `Clipboard = 5`) → dispatch "unknown" arm — because a byte in 0..=5 is ISO-control (ENQ included), which `parseSessionInfoName` rejects at generation, so no legitimate display name can start one. Both directions now pinned by tests against the **real vector bytes** in both `WireVectorTest`s.

### (c) Session audit history (US-010)
- `wifi.rs::connect_wifi` now inserts a `mirror_sessions` row after the first frame (transport `wifi`, control `quic`) and closes it in the reader task with byte/frame counters; `stop_session`'s `current_session_id` fallback covers aborted tasks (same split as USB).
- CLI: `openmirror sessions export --format json --since YYYY-MM-DD` (global flags shared with bare `sessions`) reads SQLite via new `Database::list_sessions(since)` (newest-first, `MirrorSession: Serialize`); dead `sessions.json` loader removed.

### Pre-existing bugs discovered & fixed while making the audit AC actually hold
- **Session history was silently empty**: bundled SQLite compiles with `SQLITE_DEFAULT_FOREIGN_KEYS=1` and `mirror_sessions.device_id` FKs to a `devices` table nothing ever populated (zero `upsert_device` callers) — every `insert_session`, USB *and* WiFi, failed warn-only. `insert_session` now auto-creates a devices stub (`INSERT OR IGNORE`) + regression test.
- **Double-close inflated durations**: reader task + `stop_session` fallback both wrote `ended_at`; both `update_session_end*` now guard `AND ended_at IS NULL`.
- **Companion fail-open trust gate** (appsec review): disconnect never cleared `controlAuthorized`/`currentPeerPubKey`, carrying `true` into the next handshake's key-install window (frames dispatchable pre-TOFU). Reset at control-stream close and at handshake start.
- server-apk `MirrorService` `sasFingerprint`/`peerName`/`desktopTrusted` → `@Volatile` (socket-thread writes vs main-thread `trustReceiver` reads).

### Review pass (AGENTS.md: `@code-reviewer` + `@application-security-engineer`, parallel)
- **Folded into G1**: `INSERT OR IGNORE` stub (UNIQUE(serial) edge), `ended_at IS NULL` guards, `@Volatile` trio, companion fail-open reset, cross-direction relabel tests (real vector bytes), Rust 64-byte-boundary + fallback tests (initial test append had silently not landed — review caught it), contract-header doc, flush-ordering comments.
- **Reported as follow-ups (user gate)**: ① F4 old-epoch replay — confirmed answer to "rejected?" is **no** (`decryptGated` only compares within the current epoch; `prevControlKey` never expires) — fix-or-formally-accept; ② companion control path has **no replay window at all** (pre-existing, WiFi-only); ③ `record_tx_frame()`'s bool discarded → `prepare_rekey` unreachable → epoch never rotates (pre-existing, dead rekey trigger); ④ trust receiver registered in `onStartCommand` (double-register on restart, pre-existing); ⑤ `MirrorSession` literal duplicated USB/WiFi (~40 lines); ⑥ CLI export opens `app.db` read-write (should be `READ_ONLY`); ⑦ dead accessors `currentPeerPublicKey()`/`isControlAuthorized()`; ⑧ hostname-as-alias product decision; ⑨ `frame_type`-into-AAD = coordinated wire-version bump; ⑩ PRD/App_Flow line for the name frame (technical-writer); ⑪ notification copy divergence between APKs (brand).

### Verification
- `cargo test --workspace` ✓ (37 lib tests — +7 for name sanitize/envelope; gen_vectors verify ✓; android_wire_contract with G1 pins ✓); `cargo clippy --workspace --all-targets -- -D warnings` ✓
- Gradle `:server-apk:testDebugUnitTest` (18) + `:companion-apk:testDebugUnitTest` (14) ✓ — WireVectorTest 6/5, all session-info cases green
- `npx tsc --noEmit` ✓ (only pre-existing TS6133 `SessionView.tsx:199`)

## Wave 1 G0 — Cross-language wire repair (2026-10-07)

**Prerequisite for G1** (user-approved 2026-10-07; §11 row added). Discovered during G1 investigation: three verified drifts between the Rust wire contract and the Android APKs — all pre-existing, all empirically proven, all making live features dead.

### Bug 1 — device→desktop video never parsed (both transports)
- Both APKs wrote the legacy layout `[1B frame_type=1][…][1B payload=1][4B vec len]`; Rust's `FrameDecoder` expects `bincode::serialize(Frame)` = `[4B frame_type=0][…][4B payload=0][8B u64 vec len]`. Proof: feeding device bytes to the real decoder → `invalid value: integer 257, expected variant index 0 <= i < 2`.
- **Fix**: `SocketServer.buildVideoWireFrame` + `QuicServer.buildEncryptedVideoFrame` now emit exact bincode bytes (`putInt` declaration-index variants 0/0, `putLong` u64 vec len); `BINCODE_FRAME_TYPE_VIDEO`/`BINCODE_PAYLOAD_VIDEO` consts added to `FrameCodec`.

### Bug 2 — USB/LAN desktop→device control decrypt dead (server-apk)
- `ciphertext_len` was tag-inclusive (`cipherLen - 16`) vs Rust's ct-only header; nonce was always epoch-form while Rust uses `[8B seq BE][4B stream BE]` at epoch 0 (companion's `makeNonce` already matched). Either alone fails AEAD; the combined effect: control input never decrypted on USB/WiFi-direct.
- **Fix**: top-level `parseControlWire`/`ControlWire` (ct-only, bounds-checked) + `buildWireNonce` (epoch-aware) in `SocketServer.kt`; same `parseControlWire` extraction in `QuicServer.kt`.

### Bug 3 — stale `ControlEvent` dispatch tables (both APKs)
- Arms were `0,1,2,5` (old 6-variant design, Rekey at 5) vs Rust `Touch,Key,Scroll,Rotate,Rekey = 0..4` → rekey silently dropped → key desync after desktop's `REKEY_THRESHOLD` (10M control frames). Rekey derivation parity was confirmed OK on all three sides (`openmirror-v1-{d2s|s2d}-enc-e{epoch}`), so the arm fix completes the path.
- **Fix**: both `when` tables renumbered, explicit `3 -> Rotate` no-op arms added, `4 -> Rekey`; companion `FrameCodec` CE constants corrected (`CE_ROTATE=3`, `CE_REKEY=4`, dead `CE_TEXT` removed).

### Cross-language vectors (the "cannot drift again" deliverable)
- `gen_vectors.rs` now builds canonical **video-frame** and **control-frame** wire vectors through the real writers (bincode serializer + `build_control_frame`, now `pub`), verifies byte-exact re-derivation + `FrameDecoder` roundtrip, and emits `video_frame_wire_hex` / `control_frame_wire_hex` / `control_plaintext_base64` into `crypto-vectors.json` (synced to server-apk, companion [new dir], ios-app copies).
- New `WireVectorTest.kt` in both APKs: byte-exact video encode, control parse + **AEAD open** of the Rust-generated frame (AAD `openmirror-control`), nonce layout asserts (incl. high-bit seq), hostile oversized-`cipherLen` rejection.
- New `crates/core/tests/android_wire_contract.rs`: source-pins the Kotlin dispatch tables + ct-only parse inside `cargo test` — currently the only Kotlin guard in CI (Gradle tests not yet wired; follow-up).

### Review pass (AGENTS.md: code-reviewer + application-security-engineer + minimal-change-engineer, run in parallel)
- **Folded into G0**: JUnit 4 `assertEquals` argument-order bug in my new tests (message/expected/actual — bytes were correct, assertion could never pass); 4-byte length-prefix stripped before `parseControlWire` in both control tests; `cipherLen + 16` int-overflow → ~2 GiB `OutOfMemoryError` guard (Long arithmetic, both parsers, + hostile-frame test); server-apk replay window now advances only **after** AEAD verification (forged high-seq frame previously froze control until reconnect); stale epoch-less wire comment; `android_wire_contract.rs` header corrected (kept asserts — they are the CI guard); `FrameCodec` KDoc wording (`no *reachable* callers`).
- **Reported as follow-ups (out of approved G0 scope — user gate)**: ① P1 trust-confirm receiver spoofable pre-API 33 (cached `EXTRA_RESULT_CODE` — pre-existing P1 code, appsec 🔴); ② companion `Key` arm reads `Option<char>` as `Int` → WiFi keyboard input dead (bincode field-width drift, 4th bug, code-reviewer 🟡); ③ `CryptoHelper` manual-Poly1305 BouncyCastle fallback cannot verify honest tags → API 26–27 sessions fail closed (pre-existing, appsec F5); ④ replay watermark is per-epoch not per-epoch-keypair (appsec F4); ⑤ `gradlew testDebugUnitTest` not in CI.

### Evidence (2026-10-07)
- `cargo test --workspace` → **green** (incl. `android_wire_contract`, extended `verify_vectors`) ✓
- `cargo clippy --workspace --all-targets -- -D warnings` → **green** ✓
- `./gradlew :server-apk:testDebugUnitTest :companion-apk:testDebugUnitTest` → **BUILD SUCCESSFUL** (15 + 13 tests; 6 new `WireVectorTest` cases) ✓
- On-hardware smoke test (USB + WiFi video, control, rekey) → **pending — user device run**

## Wave 0 P6 — Docs parity + clippy green + M8 re-scope (2026-10-06)

### Clippy gate green (scorecard #4)
- `cargo clippy --workspace --all-targets -- -D warnings` → **green** (was: 2 `openmirror-core` lib errors + downstream warnings). `cargo test --workspace` → green ✓.
- Fixes: removed unused `Database::conn` (`storage/mod.rs`); `map_or` → `is_some_and` (`trusted_peers.rs`); removed dead `CONTROL_STREAM` test const (`replay_guard.rs`); `seq % 30 == 0` → `is_multiple_of` and needless `&` (`frame_codec.rs` tests); trimmed 4 unused imports in `tests/security_tests.rs`; `frame_queue.rs` ffmpeg-only members (`pts`, `capacity`, `push`, `peek_latest`) annotated `#[cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]` — they are used by `feed_nal`/`screenshot` under the `ffmpeg` feature and unreachable in default builds.

### Docs-vs-code parity audit (scorecard #4)
- **README**: dropped the shipped-feature bullet "gRPC API for integrations" (no tonic anywhere in the workspace).
- **TRD stack table**: tonic 0.12 + axum 0.7 marked *planned, not yet dependencies*; `sqlx + SQLite` → `rusqlite 0.31 (bundled)`; `config crate` → dirs + serde + SQLite `app_settings`; `libimobiledevice-sys (FFI)` → custom `usbmuxd` (pairing deferred to Year 2); ffmpeg `7.x` → `8.x (optional feature)`; wgpu `22.x` → `24.x (optional feature)`.
- **TRD**: CLI described as a direct library (gRPC self-call planned); SQLCipher bullet → *planned, not yet implemented (technical debt)* — at-rest encryption does not exist today (plain rusqlite).
- **Backend_Schema**: §5.2 relay PostgreSQL tables marked *planned, not yet implemented (Year 2)* (header + section heading). Local schema verified against `crates/core/migrations/001_init.sql` — all 7 tables present in both; `users` column-exact.
- **PRD G2** (5,000 stars in 60 days) marked *unverified — no benchmark source*, conflicting with §1.8's 6-month horizon (reconcile at next PRD revision).
- Relay claims elsewhere (TRD §6 "planned, not yet implemented", README "planned per docs/TRD") were already honest — unchanged.

### M8/iOS drift resolved (scorecard #9 — approved 2026-10-06)
- User approval: **M8 (iOS USB) re-scoped to Year 2**. Implementation_Plan §6.1 phase table, §6.2 Phase 8 heading, and §6.3 milestone row annotated. Build Progress entries (usbmuxd pairing cluster removed, `start_ios_usb_session` unregistered, iOS frame format deferred to Year 2) are authoritative for iOS USB. M7 (iOS WiFi read-only — PRD G1) stays on the Year-1 schedule.

## Mirror View Device Frame — D1–D8 (2026-10-06)

### Touch contract (D1)
- **`controls/input.rs`**: `map_touch_coords` maps canvas-relative CSS px → device px — `dev = (canvas / canvas_size) * frame_size`, clamped; bezel/backdrop/viewport/DPR never enter the transform; zero/non-finite dims → (0,0). 9 unit tests (was 4).
- **`render/mod.rs`**: `compute_render_rect` out of the touch path — kept as the unit-tested fit-formula reference (`#[allow(dead_code)]`).

### Presentation (D2/D6)
- **`styles/globals.css`**: CSS container-query fit on `.device-frame` (no JS/Rust fit math in the render path); radius `clamp(24px, 0.1 × rendered short edge, 48px)`; 5px black bezel ring as layout-neutral `box-shadow` (never a border); `--mirror-backdrop` = `#ffffff` light / `#0f172a` dark.
- **`SessionView.tsx`**: connection/SAS overlays + iOS read-only banner anchored inside the frame (exact text: `iPhone screen — view only | Control requires companion setup →`); REC badge and toolbar stay viewport-level; pre-first-frame placeholder at the device's last-known aspect (`sessionStorage["om-aspect:<serial>"]`, 9/19.5 first-ever).

### Scale modes (D3) & transitions (D4)
- **`SessionView.tsx` / `Toolbar.tsx`**: Fit / Native 1:1 / Integer 2x cycle wired to persisted `defaultScaleMode` (localStorage `openmirror-settings`); dead `("1x"|"2x")` state removed (`grep '"1x"'` → 0 hits in `src`); native/integer use `overflow-auto` scroll containers.
- **`globals.css`**: 150ms ease-out width/height morph on ratio change; `prefers-reduced-motion` → no transition; `transitionend` re-syncs the canvas backing.

### Capture purity (D5)
- **`render/mod.rs`**: `Renderer::screenshot` encodes the raw device frame only (backdrop/bezel can never enter); `set_time_base((1,1))` fixes `take_screenshot` always failing with "encoder timebase is not set"; PNG-dims == frame-dims tests (incl. NV12→PNG chain) + byte-exact recorder NAL test (`core/src/recording.rs`). *(PNG/screenshot tests are `#[cfg(feature = "ffmpeg")]` — not run by CI's plain `cargo test --workspace`; the recorder NAL test runs under it)*

### Evidence (2026-10-06)
- `cargo test -p openmirror-desktop` → 26 passed ✓; `cargo test --workspace` → green ✓
- Playwright → 64 passed / 2 pre-existing env failures (`empty state when no devices`, `security panel opens and closes` — both need `cargo tauri dev`); mirror-view suites: `mirror-view.spec` 8, `mirror-view-states.spec` 10, `mirror-view-validation.spec` 8
- `tsc --noEmit` → 1 pre-existing TS6133 (`SessionView.tsx:182`)
- `cargo clippy --workspace -- -D warnings` → **not green**: 2 pre-existing `openmirror-core` errors (unused `Database::conn` at `crates/core/src/storage/mod.rs:31`, `map_or` at `crates/core/src/crypto/trusted_peers.rs:51`). Because the run aborts there, run plain `cargo clippy --workspace --all-targets` to see the rest: 3 pre-existing dead-code warnings in `crates/desktop/src/render/frame_queue.rs` (`pts`, `capacity`, `push`/`peek_latest`) + 1 in the desktop lib test. D6's "`cargo clippy` + Playwright a11y suite green" AC stays unchecked (a11y suite: 12/12 ✓)
- Supersedes the "Tests Passed" counts below — they predate this work.

## Phase 5 Complete (2026-09-20)

### TOFU Trust Model
- **`trusted_peers.rs`**: New file — `TrustedPeers` struct with load/trust/is_trusted/remove/list, SSH-style `~/.openmirror/trusted_peers` file (0600 perms)
- **`wifi.rs`**: After handshake, checks trusted_peers; if match → auto-verifies SAS, emits `session:auto-trusted`
- **`session.rs`**: `verify_fingerprint` persists peer to trusted_peers file
- **`SessionView.tsx`**: Listens for `session:auto-trusted` event, auto-sets sasVerified
- **`QuicServer.kt`**: `isDesktopTrusted`/`trustDesktop`/`forgetDesktop` via SharedPreferences, `onConnected(sas, trusted)` callback

### Companion Settings
- **`SettingsActivity.kt`**: New file — nickname EditText, resolution Spinner (Auto/720p/1080p/1440p), bitrate SeekBar (1-20 Mbps), trust management
- **`activity_settings.xml`**: New layout matching companion dark theme
- **`MdnsAdvertiser.kt`**: `advertise(port, nickname)`, adds `nick` TXT record
- **`MirrorService.kt`**: Reads settings before creating encoder, applies resolution/bitrate caps, passes nickname to mDNS
- **`WifiDevice`**: Gains `nickname: Option<String>`, parsed from mDNS `nick` TXT record

### Connection Migration
- **`quic.rs`**: Endpoint bind changed from `127.0.0.1:0` to `0.0.0.0:0`, quinn handles WiFi roaming natively

### Code Review Fixes
- `trusted_peers.rs`: Use `CryptoError::Io` instead of `CryptoError::KeyDerivationFailed` for fs errors
- `trusted_peers.rs`: Deduplicated `load()` → delegates to `load_from()`
- `trusted_peers.rs`: Added tests for malformed input, empty file, missing file
- `QuicServer.kt`: Removed dead `isDesktopTrusted(desktopPubkey)` overload (always returned false)
- `SettingsActivity.kt`: Uses shared `MirrorQuicServer.PREFS_NAME` constant

## Completed Work

### ADB Integration (`crates/core/src/transport/adb.rs`)
- Device `RFCR90X7R5Z` detected after fixing ADB parsing (use `starts_with("List of devices")` instead of unconditional `.skip(1)`)
- `forward_port` Tauri command calls `adb::launch_app_process()` after port forward
- Dead code removal: `install_apk`, `check_server_installed`, `DeviceEvent`, `watch_devices`, `Display` impl — 223→165 LOC
- **Cycle #2**: Removed `push_file` (12 LOC), `deploy_companion` (66 LOC) — never called

### Android (`android-server/`)
- `PermissionActivity.kt`: checks `isMirrorServiceRunning()` before showing dialog → finishes immediately if already running

### wgpu Pipeline (`crates/desktop/src/render/`)
- Surface config: `alpha_mode: Opaque`, `present_mode: Fifo` (GPU validation fix)
- Latency tracking via `last_frame_arrival_ms` atomic
- HW acceleration decoder selection: `h264_vaapi`/`vdpau`/`nvdec` (Linux), `h264_videotoolbox` (macOS), `h264_d3d11va`/`dxva2`/`cuvid` (Windows), fallback to software

### Frontend (`crates/desktop/src/`)
- Connection status text on canvas via `connStatus`
- Polling interval 2s → 500ms
- Keyboard shortcuts: F11 (fullscreen), Ctrl+W/Cmd+W (disconnect with confirm)
- Toolbar auto-hides after 3s, session timer
- Specta bindings: `collect_commands![]`, `Builder::<tauri::Wry>::new()`, `builder.export(Typescript::default(), "../src/bindings.ts")`

### Ponytail Audit (Cycle #1)
- ~530 LOC dead code cut
- 7 deps removed from core `Cargo.toml` (`sqlx`, `keyring`, `dirs`, `serde_json`, `tracing`, `anyhow`, `thiserror`)
- 2 deps removed from desktop `Cargo.toml` (`anyhow`, `thiserror`)
- `db/` module (375 LOC) deleted
- `relay/` crate deleted (Phase 5 premature)
- `companion-apk/`, `BroadcastExtension/`, stale iOS `Sources/` dupes deleted
- Empty placeholder modules zeroed (`discovery/`, `video` in core; `platform/`, `state` in desktop)
- `start_session`, `get_fingerprint` Tauri commands removed
- `configure_decoder()`, `WgpuPipeline::resize()` dead functions removed
- `ThemeToggle.tsx` zeroed
- `settings.gradle.kts` fixed — removed `include(":companion-apk")`

### Ponytail Audit (Cycle #2 — continued cleanup)
- **Renderer**: Removed `Rotation` enum (single `Deg0` variant), inlined behavior, updated `compute_render_rect` signature
- **Renderer**: Added 3 unit tests for `compute_render_rect`
- **Dead modules**: Deleted `audio.rs` (2-line stub), removed `mod audio`
- **Clippy fixes**: `is_multiple_of`, `div_ceil` × 2, unused imports
- **`adb.rs`**: Deleted `push_file` (12 LOC), `deploy_companion` (66 LOC) — never called
- **`device.rs`**: Removed dead `deploy_and_launch` Tauri command (frontend uses `forward_port`)
- **`encrypted_video.rs`**: Removed `EncryptedTransport` dead struct (40 LOC) — never instantiated
- **`quic.rs`**: Removed `server_fingerprint`, `confirm_repin`, `unpin_server` (30 LOC) — cert pinning API never called
- **`quic.rs`**: Removed no-op `TransportConfig` setup, `generate_self_signed_cert`, `make_server_endpoint` (server-side never built)
- **`usbmuxd.rs`**: Removed `with_connect_timeout`, `with_keepalive` builder methods, `keepalive_interval` field, `pair_records` field
- **`usbmuxd.rs`**: Removed iOS pairing cluster (5 functions: `plist_handshake`, `is_waiting_for_trust`, `handle_pairing_retry`, `is_paired`, `store_pair_record`)
- **`session.rs`**: Removed dead `_arrival_ms` variable
- **`session.rs`**: `start_ios_usb_session` marked `#[allow(dead_code)]` — not registered yet
- **`recording.rs`**: Removed `is_recording` field (write-only, redundant with `child.is_some()`)
- **`mdns.rs`**: Removed `DiscoveredDevice::is_ios_readonly()` and `capabilities()` — never called
- **`aead.rs`**: Removed `Ciphertext::len()` and `is_empty()` — never called
- **`keypair.rs`**: Removed `impl AsRef<[u8]> for PublicKey` — never called
- **`wifi.rs`**: Removed dead `check_wifi_connectivity` Tauri command — never invoked from frontend
- **`database.rs`**: Deleted file (dead Tauri command + `SessionInfo` struct)
- **`db.rs`**: Removed `get_recent_sessions` method and `SessionInfo` struct — dead code
- **`lib.rs`**: Removed `deploy_and_launch`, `check_wifi_connectivity`, `start_ios_usb_session`, `get_recent_sessions` from `collect_commands!`

### Wire Protocol Fix (Critical)
- **`android-server/server-apk/.../SocketServer.kt`**: Fixed bincode encoding mismatches causing `invalid value: integer 769` error:
  - Frame header: 25→21 bytes (removed phantom extra 4 bytes in allocation)
  - Ciphertext length: 8→4 bytes (`Vec<u8>` uses 4-byte LE length in bincode, not 8)
- **Rust side**: Already correct (bincode round-trip tests pass)
- **Control frames**: Desktop already uses custom wire format matching Android expectations

### Frontend TypeScript Fixes
- **`EmptyState.tsx`**: Removed unused `Usb`, `Wifi` imports
- **`Onboarding.tsx`**: Removed unused `Tablet` import
- **`useDeviceDiscovery.ts`**: Fixed `settings` destructuring (store is flat, not nested), removed unused `devices`, typed `invoke` calls with generics
- **`useSession.ts`**: Added missing `sasVerified: false` to session creation
- **`SessionView.tsx`**: Fixed `settings` destructuring
- Frontend now builds clean (`tsc && vite build` passes)

### Diagnostics
- `tracing_subscriber::fmt().with_env_filter(...)` with fallback `openmirror=debug`
- All `tracing::*` calls tagged with `[diag]` prefix
- Reader task logs `capture_to_arrival_ms`
- `adb_integration.rs` ffprobe validation after stream

## Cycle #1 — Renderer Rewrite & Transport Unification

### Renderer Rewrite (Critical)
- **`crates/desktop/Cargo.toml`**: `gpu` feature now default
- **`crates/desktop/src/render/mod.rs`**: CPU JPEG → GPU NV12→RGBA via wgpu compute shader
- **`crates/desktop/src/render/decoder.rs`**: Added ponytail comment about hw_device_ctx
- **`crates/desktop/src/pages/SessionView.tsx`**: Updated to handle `rgba` instead of `jpeg`
- **Deleted**: `jpeg_encoder.rs` (125 lines)

### QUIC Transport (High)
- **`crates/core/src/transport/quic.rs`**: Added ponytail comment explaining TLS suffices for control encryption
- **`ios-app/OpenMirrorApp/Sources/QUICServer.swift`**: Added ponytail comment documenting iOS custom frame format (deferred to Year 2)

### Session Management (High)
- **`crates/desktop/src/commands/mod.rs`**: Added `reader_task` field to `SessionState`
- **`crates/desktop/src/commands/session.rs`**: Store reader handle, abort on `stop_session`

### DB Init Race Condition (High)
- **`crates/desktop/src/lib.rs`**: DB init awaited before renderer starts

### Dead Code Cleanup (Medium)
- **`crates/core/src/transport/usbmuxd.rs`**: Deleted `IproxyForwarder` (65 lines)
- **`crates/desktop/src/`**: Deleted 23 duplicate `.js` files

## Tests Passed
- 27 core unit tests ✓
- 19 desktop unit tests ✓ (added 3 compute_render_rect tests)
- 30 crypto integration tests ✓
- 2 USB transport tests ✓
- 1 gen vectors test ✓

## Technical Debt Documented
- iOS uses custom encrypted frame format (not bincode) — deferred to Year 2
- QUIC control encryption via E2E requires `FramePayload::EncryptedControl` variant — added when defense-in-depth needed
- HW decoder `hw_device_ctx` setup differs per platform — falls back to software if unavailable
- `start_ios_usb_session` not registered in lib.rs yet — iOS USB support Year 2
- Wire protocol types (`AudioFrame`, `ErrorFrame`, `Codec::Opus`, `TextEvent`, `RotateEvent`) kept for forward compatibility

## Blocker (resolved)

### Specta build failure
- **RESOLVED (2026-10-06):** builds and tests are green again on the `stable` toolchain; the pins under "Current toolchain config" below now match the repository.
```
error[E0658]: use of unstable library feature `debug_closure_helpers`
  → specta-2.0.0-rc.25/src/datatype/attributes.rs:178:29
```

- **Root cause**: `specta` 2.0.0-rc.25 uses `fmt::from_fn` gated by `debug_closure_helpers`, unstable on Rust 1.88.0–1.89.0
- **Fix attempt 1**: `channel = "1.89.0"` → feature still unstable
- **Fix attempt 2**: Downgrade to `specta = "=2.0.0-rc.21"` + `specta-typescript = "0.0.11"` — build not yet tested
- Likely stabilized in Rust 1.90.0 (releases ≈July 16, 2026)

### Current toolchain config
- `rust-toolchain.toml`: `channel = "stable"`; workspace pins: `specta = "=2.0.0-rc.22"`, `tauri-specta = "=2.0.0-rc.21"`, `specta-typescript = "=0.0.9"`

## Next Steps
1. Build: `cargo build -p openmirror-desktop 2>&1`
2. If build passes: `npm run build && WINIT_UNIX_BACKEND=x11 GDK_BACKEND=x11 RUST_LOG=openmirror=debug cargo run -p openmirror-desktop`
3. If rc.21 API mismatch: adjust code or ~~bump to nightly toolchain~~ (resolved — stable channel pinned)
