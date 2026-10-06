# Mirror View Presentation Plan — iPhone Mirroring-Style Device Frame

> **Status:** PLAN ONLY — not approved for execution. No code changes are authorized by this document.
> **Execution status (2026-10-06):** Phases D1–D8 have since been executed; changes sit pending release under `CHANGELOG.md` → `## Unreleased`. This document is retained as the planning record — acceptance boxes are ticked only where repo evidence exists.
> **Scope:** Desktop mirror view presentation (Rust layout math + React/Canvas presentation + input mapping).
> **Reference:** macOS iPhone Mirroring — device shown at true native aspect ratio inside a rounded-corner
> bezel with a subtle shadow, floating centered over a dark backdrop *(superseded — shipped: theme backdrop)*. Zero distortion. (See PRD F4.9/F4.10,
> TRD §2.1 "Mirror Presentation", App_Flow §3.3 Screen 3.)

---

## 1. Objective

Replace the current full-viewport black-letterbox canvas with a device-frame presentation:

| Property | Target |
|---|---|
| Aspect ratio | Exact frame ratio (`frame_w × frame_h`), never stretched |
| Device frame | Rounded-corner bezel (radius ≈ 40px desktop, scaled), 4–6px bezel border, soft outer shadow *(superseded — shipped: radius `clamp(24px, 0.1 × rendered short edge, 48px)`, 5px black bezel ring as layout-neutral `box-shadow` (never a border), per-theme outer shadow — TRD §2.1)* |
| Placement | Device rect centered; backdrop (theme background `#0f172a` dark / `#ffffff` light) fills the rest |
| Scale modes | Fit (default) / Native 1:1 / Integer 2x — wired to existing `defaultScaleMode` setting |
| Input | Taps/drags land pixel-exact on device coordinates under every mode, including bezel offset *(superseded — shipped: the bezel never enters the transform; canvas ≡ device frame, pure proportional mapping — D1, TRD §2.1)* |
| Capture purity | Screenshots/recordings contain device frame only — never backdrop or bezel (F4.10) |
| Cost | Zero added per-frame cost: presentation is CSS compositing, not shader/render work |

## 2. Non-goals (explicit)

- **No wgpu surface on the Tauri window** — `crates/desktop/src/render/mod.rs` documents this constraint; the presentation must not resurrect it.
- No "Fill" scale mode (not in `defaultScaleMode` type; YAGNI — add only if requested).
- No per-device bezel artwork / device-specific frame images (generic bezel only).
- No changes to crypto, transport, protocol, Android, iOS, or relay (AGENTS.md: one domain per change).
- No frame-pipeline rework (the base64-over-event pipeline is known debt — tracked, out of scope here).
- No cursor hiding, no reflection/gloss effects, no notch/Dynamic-Island rendering.

## 3. Current state (verified in code)

> *Post-execution note: this table records the pre-D1/D2 baseline the plan was written against (superseded by D1–D8); the shipped end state is described in TRD §2.1.*

| # | Fact | Location |
|---|---|---|
| 1 | Rust decodes → NV12 → wgpu compute → RGBA → base64 → `render:frame` event | `crates/desktop/src/render/mod.rs:195-211` |
| 2 | WebView canvas draws with its **own duplicated** fit math on solid black | `crates/desktop/src/pages/SessionView.tsx:104-126` |
| 3 | Rust `compute_render_rect` = fit-only; used for touch mapping | `crates/desktop/src/render/mod.rs:30-55` (+3 unit tests) |
| 4 | `map_touch_coords` inverts #3; viewport-based, clamps to rect | `crates/desktop/src/controls/input.rs:4-40` (+5 unit tests) |
| 5 | `scaleMode` state `("fit"\|"1x"\|"2x")` is **dead** — cycles in UI, never read by draw path | `SessionView.tsx:250-257` |
| 6 | Settings store already persists `defaultScaleMode: "fit"\|"native"\|"integer"` — also never read by draw path | `types/settings.ts:8`, `settingsStore.ts:20` |
| 7 | Toolbar Scale button exists, cycles dead state | `Toolbar.tsx:124-128` |
| 8 | Screenshot = Rust raw-frame PNG (device-only, unaffected by CSS) | `render/mod.rs:259-290` |
| 9 | Recording = raw H.264 piped to system ffmpeg (device-only, unaffected by CSS) | `crates/core/src/recording.rs` |
| 10 | Canvas resolution synced to CSS size × DPR | `SessionView.tsx:162-176` |
| 11 | Rotation sends `ControlEvent::Rotate`; toolbar button wired | `commands/input.rs:224`, `Toolbar.tsx:115-118` |
| 12 | Test infra exists: Rust unit tests, Playwright (`tests/{flows,accessibility,security}`), Maestro | `crates/desktop/playwright.config.ts`, `maestro/flows/` |

**The two problems this plan fixes:** (a) presentation is a flat black letterbox instead of the reference
device-frame look; (b) scale modes are dead code in two mutually inconsistent type shapes.

## 4. Target architecture

```
┌ viewport (theme backdrop, fills window) ────────────────────┐
│ ┌ device-frame (centered; aspect-ratio: frame_w/frame_h) ─┐ │
│ │  bezel border + border-radius + box-shadow (CSS only)   │ │
│ │  ┌ canvas (100% × 100% of frame, radius-clipped) ─────┐ │ │
│ │  │  decoded RGBA frames drawn 1:1 to frame rect       │ │ │
│ │  └────────────────────────────────────────────────────┘ │ │
│ └──────────────────────────────────────────────────────────┘ │
└──────────────────────────────────────────────────────────────┘
```

**Single-source-of-truth decision (the crux):**
CSS layout (`aspect-ratio` + `max-width/max-height: 100%` + flex centering) *is* the fit math — the
browser layout engine computes it natively. Therefore:

- **Visual layout:** CSS is the source of truth. Delete the duplicated fit math in `SessionView.tsx`.
- **Touch mapping:** the canvas element now equals the device rect *exactly*, so mapping collapses to a
  pure proportional scale from canvas-relative coords → frame coords (bezel/viewport no longer enter the
  equation). `map_touch_coords` becomes simpler, not more complex.
- **Rust `compute_render_rect`:** retained for anything viewport-rect-dependent (screenshot region
  annotations, future native overlay) and as the unit-tested reference implementation the CSS behavior is
  checked against.

**Mode semantics (defined once, used everywhere):**

| Mode | Device-frame size | Canvas |
|---|---|---|
| `fit` | Largest rect with frame aspect fitting viewport | 1:1 draw, no internal letterbox |
| `native` | `frame_w × frame_h` CSS px (DPR-independent), scroll/pan if larger | 1:1 |
| `integer` | `2 × frame_w × 2 × frame_h` CSS px, scroll/pan if larger | 1:1 |

## 5. Phases (one task = one phase = one PR)

Dependency order: **D1 → D2 → D3 → D4 → D5 → D6 → D7 → D8**. D4 and D5 are parallelizable after D3.
Each phase must land green on `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`,
and existing Playwright suites before the next begins.

---

### D1 — Layout contract & touch-mapping rewrite (Rust)

**Goal:** Make the coordinate contract match the target architecture, with tests, before any UI moves.

**Changes:**
1. Redefine `map_touch_coords` contract: inputs become **canvas-relative** coords + canvas size + frame
   size (viewport dims removed). Mapping: `dev = (canvas_coord / canvas_size) * frame_size`, clamp to
   frame. Update doc comment to state the contract explicitly (canvas ≡ device rect).
2. Audit every call site of `map_touch_coords` / the Tauri command that feeds it (grep `map_touch_coords`,
   `send_touch`) — frontend must send coords relative to the canvas element (`offsetX/offsetY` or
   `getBoundingClientRect` subtraction), not the viewport. Fix the sender if it currently sends viewport coords.
3. Keep `compute_render_rect` + its tests unchanged (reference impl), but update its doc comment to say
   it is **no longer** in the touch path.
4. Add proptest-style edge tests: bezel-insensitive by construction, DPR-scaled CSS size vs backing store
   size, zero/negative sizes, coords outside canvas clamped.

**Files:** `crates/desktop/src/controls/input.rs`, `crates/desktop/src/commands/input.rs`,
touch sender in `SessionView.tsx` (coordinate origin only — no visual change).

**Acceptance criteria:**
- [x] `map_touch_coords` no longer takes viewport dimensions; all 4 old tests rewritten to the new contract
      and passing; ≥4 new edge tests.
- [x] Click at every corner and center of the canvas maps to the corresponding frame corner/center (unit test).
- [ ] No visual change in this PR (draw path untouched).
- [x] `cargo test -p openmirror-desktop` green.

> **Release note:** D1 and D2 ship in the same release train (sequenced commits, one PR series) — the
> coordinate contract and the device-frame presentation are never released in isolation, so PRD/TRD
> describe the combined end state (no released build exposes the D1 contract under the old letterbox UI).

**Estimate:** 0.5–1 day. **Risk:** low — mechanical, fully unit-testable.

---

### D2 — Frame wrapper & backdrop (CSS presentation, fit mode only)

**Goal:** Land the visual look of the reference image for the default `fit` mode.

**Changes:**
1. `SessionView.tsx`: restructure to the target layout — viewport div (theme background token, **not**
   `black`) → device-frame div (`aspect-ratio: var(--frame-aspect)`, flex-centered, `max-width/max-height:100%`,
   bezel border, `border-radius`, `box-shadow`, `overflow:hidden`) → canvas filling the frame 100%.
2. Frame aspect set from first frame's `width/height` (`render:frame` payload already carries both);
   update on dimension change (rotation) via CSS custom property.
3. Delete the duplicated fit/letterbox math in the draw handler (`scale/dw/dh/dx/dy` block) — draw the
   frame at `0,0,canvas.width,canvas.height` since canvas ≡ frame rect now.
4. `syncCanvasSize` retargets to the **device-frame element** (its parent), not the full viewport.
5. Connect `compute_render_rect` parity: add a Rust unit test asserting the CSS-equivalent fit formula
   (documented in the test as the contract) so drift is caught by review.

**Files:** `SessionView.tsx`, `styles/globals.css` (tokens: `--bezel-width`, `--frame-radius`,
`--frame-shadow`), maybe `theme.ts`.

**Acceptance criteria:**
- [x] Device centered over theme backdrop, exact aspect ratio, rounded corners, shadow — matches reference. *(structural properties verified by Playwright; visual side-by-side vs reference = D6 AC, unchecked)*
- [x] No black letterbox bars (backdrop shows instead); no stretching in any window resize.
- [x] Zero change to screenshot/recording output (both are Rust-side; verify by capture in D7).
- [ ] Existing Playwright flows + `maestro/flows/desktop_toolbar.yaml` still pass.
- [x] No new dependencies.

**Estimate:** 1 day. **Risk:** medium — DPR rounding can cause 1px seams between canvas and frame border
(mitigate: canvas CSS `display:block`, integer rounding in one place, visual check at 100/125/150% DPR).

---

### D3 — Scale modes: wire the dead state

**Goal:** Make Fit / Native / Integer actually work, unifying the two conflicting type shapes.

**Changes:**
1. Replace dead `scaleMode` local state with the persisted `defaultScaleMode` from `settingsStore`
   (`"fit" | "native" | "integer"` — the store wins; `SessionView.tsx:250-257` `("1x"|"2x")` shape dies).
2. Toolbar `onScale` cycles store value (persisted automatically by Zustand persist if configured;
   otherwise call `setDefaultScaleMode`).
3. Mode → CSS: `fit` as in D2; `native` → `width: frame_w px; height: frame_h px` (cap by a scroll
   container); `integer` → `2×`. Overflow in native/integer: the viewport becomes scrollable
   (`overflow:auto`) so off-screen regions are reachable.
4. Touch coords stay correct by construction (D1 contract) under scroll — verify: subtract container
   `scrollLeft/scrollTop` before canvas-relative mapping; add test.

**Files:** `SessionView.tsx`, `Toolbar.tsx`, `settingsStore.ts` (no type changes expected).

**Acceptance criteria:**
- [x] All three modes visibly distinct; switching mid-session re-lays out without restart.
- [x] Mode persists across app restart (setting read at session open).
- [x] Tap accuracy in all 3 modes verified (unit tests for scroll-offset path + manual matrix). *(superseded — shipped: scroll offsets never enter the mapping; verified by Playwright `mirror-view.spec` scroll test + D7.3 corners+center matrix, not Rust unit tests)*
- [x] No dead `scaleMode` remnants (`grep '"1x"'` → 0 hits in src).

**Estimate:** 1 day. **Risk:** medium — scroll + touch origin interactions; covered by D1 contract tests.

---

### D4 — Rotation & resize transitions

**Goal:** Smooth aspect-ratio change like the reference (no jump-cut), per App_Flow edge case.

**Changes:**
1. CSS transition on device-frame size/aspect (`transition: ... 150ms ease-out`; aspect-ratio property
   is not transitionable — animate width/height jointly or use `scale` trick; choose the smallest that
   looks correct, document choice in code comment).
2. `prefers-reduced-motion: reduce` → disable transition (a11y).
3. Debounce rapid dimension changes (landscape↔portrait flapping) to the latest value.
4. Verify rotation flow end-to-end: toolbar rotate → device rotates → frame aspect updates ≤ next frame.

**Files:** `SessionView.tsx`, `globals.css`.

**Acceptance criteria:**
- [x] Rotate device → frame morphs smoothly, no layout flash, backdrop never gaps.
- [x] Reduced-motion honored.
- [x] Maestro/Playwright: add one rotation flow assertion if harness supports it; otherwise manual test
      note in PR.

**Estimate:** 0.5–1 day. **Risk:** low–medium (CSS aspect transition is the only uncertain bit; fallback =
no animation, just correct re-layout — degrade gracefully).

---

### D5 — Capture purity regression guard (F4.10)

**Goal:** Prove backdrop/bezel can never enter screenshots or recordings.

**Changes:**
1. Document in code: `Renderer::screenshot` and `Recorder` capture the raw device frame by design;
   presentation is WebView-only and must never be added to these paths.
2. Add integration test: start a mock frame feed → `take_screenshot` → assert PNG dimensions ==
   `frame_w × frame_h` (proves no viewport/backdrop included).
3. Recording: assert `Recorder` stdin receives Annex-B NALs of frame size (existing behavior — pin it).

**Files:** `crates/desktop/tests/` (new test file), comment in `render/mod.rs`, `recording.rs`.

**Acceptance criteria:**
- [x] Screenshot dimensions == device frame dimensions (automated).
- [ ] No presentation-layer imports/logic in Rust capture path (grep guard in PR description).

**Estimate:** 0.5 day. **Risk:** low.

---

### D6 — Visual polish & states

**Goal:** Match the reference's restraint; integrate with existing overlays.

**Changes:**
1. Bezel/shadow/radius tokens tuned to reference proportions (radius scales mildly with frame size —
   clamp 24–48px; keep as one formula, not a table).
2. Connection-loss / iOS read-only / reconnecting overlays anchored **to the device frame**, not the
   viewport (App_Flow §3.3).
3. Latency/session badges stay in toolbar (viewport-level) — no change.
4. Light-mode pass: backdrop `#ffffff`, shadow strength adjusted per theme (theme.ts resolved token).
5. Empty state: before first frame, show frame outline placeholder at last-known aspect (avoid layout
   jump when frame 1 arrives).

**Files:** `SessionView.tsx`, `globals.css`, overlay components.

**Acceptance criteria:**
- [ ] Screenshot vs reference side-by-side in PR description (dark + light).
- [x] All overlays correct in both themes; no overlay escapes the frame bounds.
- [ ] `cargo clippy` + Playwright a11y suite green.

**Estimate:** 1 day. **Risk:** low.

---

### D7 — Validation matrix

**Goal:** Prove acceptance criteria across the real matrix before calling it done.

**Checks (record evidence in PR):**
1. **Aspect correctness:** devices portrait 19.5:9, landscape, Android 20:9, iPad 4:3 — photo/video of
   each; assert no distortion (compare rendered frame aspect to source frame aspect within 1px).
2. **DPR:** 100% / 125% / 150% (Windows) / 200% — no seams, no blurry canvas.
3. **Input:** tap accuracy at corners+center in all 3 modes × 2 orientations (use Playwright click +
   device-side `getevent`-style verification if available, else unit tests + manual log evidence).
4. **Capture:** screenshot PNG dims == frame dims; recording MP4 plays, shows device frame only.
5. **Perf:** no regression in frame timing — `render:metrics` `encode_us` + queue depth before/after
   within noise; presentation adds 0 Rust-side work (by construction — verify no new per-frame emits).
6. **Platforms:** Linux X11 + Wayland, macOS, Windows (CI matrix build at minimum; manual smoke where CI
   can't run GPU).

**Estimate:** 1 day. **Risk:** low; this phase exists to catch the accumulation of D2–D6 risks.

---

### D8 — Docs sync & release notes

**Goal:** Docs match shipped behavior.

**Changes:**
1. PRD F4.4/F4.9/F4.10 → mark implemented where the doc tracks status; TRD §2.1 presentation table →
   verify every row reflects final values (adjust numbers if tuning changed them in D6).
2. App_Flow §3.3 → confirm edge-case wording matches (rotation transition, native-mode panning).
3. `compatibility.md` — note DPR/OS quirks discovered in D7.
4. `CHANGELOG.md` entry under Unreleased.
5. Screenshot in README/docs of the new mirror view (device frame + backdrop).

**Estimate:** 0.5 day.

---

## 6. Sequencing & effort summary

| Phase | Depends on | Effort | PR size |
|---|---|---|---|
| D1 Layout contract | — | 0.5–1 d | S |
| D2 Frame + backdrop | D1 | 1 d | M |
| D3 Scale modes | D2 | 1 d | M |
| D4 Rotation transition | D2 (parallel with D3) | 0.5–1 d | S |
| D5 Capture guard | D1 (parallel anytime) | 0.5 d | S |
| D6 Polish & states | D3, D4 | 1 d | S–M |
| D7 Validation | D6 | 1 d | (evidence PR) |
| D8 Docs sync | D7 | 0.5 d | S |

**Total: ~6.5–7.5 working days**, 8 PRs (AGENTS.md: one task, one phase, one PR).

## 7. Risk register

| Risk | Likelihood | Mitigation |
|---|---|---|
| Coordinate-contract change breaks touch silently | Medium | D1 lands first with tests; every later phase inherits the verified contract |
| DPR/rounding seams at canvas↔bezel edge | Medium | Integer rounding in one place; D7 DPR matrix; fallback `outline` instead of border |
| CSS aspect-ratio transition not animatable cleanly | Medium | Graceful fallback: instant re-layout (correctness > animation) |
| Scroll in native/integer modes breaks coord origin | Medium | Scroll offset in mapping + tests (D3 acceptance) |
| Scope creep (fill mode, device artwork, notch rendering) | High (historical) | §2 Non-goals; reject in review; ponytail rule |
| Dead-state divergence recurring (`1x/2x` vs `native/integer`) | Low | D3 deletes old shape; grep guard in acceptance |
| Frame pipeline (base64/events) perf ceiling masks presentation gains | Known | Out of scope by design; referenced as separate debt item |

## 8. Test strategy

- **Unit (Rust):** coordinate mapping contract (D1), fit-formula parity reference (D2), capture dims (D5).
- **Component/E2E (Playwright):** mode cycling + persistence, overlay anchoring, backdrop color;
  extend `tests/flows` + `tests/accessibility`.
- **Device (Maestro):** keep `desktop_toolbar.yaml` green; add rotation assertion if feasible.
- **Manual evidence (D7):** photo matrix + DPR + platform smoke, attached to PR.

## 9. Definition of Done (feature-level)

1. Reference look reproduced (dark + light) per PRD F4.9.
2. Three scale modes functional and persisted; zero dead scale state.
3. Touch pixel-exact in every mode × orientation (automated where possible).
4. Screenshots/recordings device-frame-only, proven by test (F4.10).
5. Rotation transition smooth, reduced-motion respected.
6. All CI gates green; no new crates; no per-frame cost added.
7. Docs (PRD/TRD/App_Flow/compatibility/CHANGELOG) reflect shipped behavior.

## 10. Open questions (the remaining ~10%)

1. **Bezel radius scaling:** fixed 40px vs proportional (frame-diagonal-derived)? *Recommendation: clamped
   formula (24–48px); decide visually in D6.*
2. **Native/integer overflow UX:** scrollbars visible vs hidden-with-drag panning? *Recommendation: hidden
   scrollbars, wheel/drag pan — decide in D3 against the reference's behavior.*
3. **Backdrop token:** pure theme background vs subtle vertical gradient (reference shows gradient-ish
   desktop)? *Recommendation: flat theme token first (smallest), gradient only if D6 side-by-side demands it.*
4. **Frame aspect before first frame:** show placeholder at 9:19.5 guess vs no frame? *Recommendation:
   outline placeholder at last-known aspect, 9:19.5 on first-ever session.*
5. **Fit-mode overscan:** should fit allow ~2% bleed to avoid hairline gaps (some browsers round `aspect-ratio`
   down)? *Verify in D2; only add if a seam is actually observed.*

---

*Plan authored for OpenMirror per AGENTS.md (smallest correct implementation; no new architecture beyond
what docs require; phased PRs). Execution requires explicit approval of this plan.*
