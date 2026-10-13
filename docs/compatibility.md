# Device Compatibility Matrix

## Tested Devices

| Device | Android | USB | WiFi | Touch | Keyboard | Scroll | Notes |
|--------|---------|-----|------|-------|----------|--------|-------|
| Samsung Galaxy S23 | 14 | ✅ | ✅ | ✅ | ✅ | ✅ | Primary dev device, WiFi via QUIC |
| Google Pixel 7 | 14 | 🔲 | 🔲 | 🔲 | 🔲 | 🔲 | Not yet tested |

## Compatibility Legend

- ✅ = Working
- ⚠️ = Partial (known issues)
- 🔲 = Not yet tested
- ❌ = Not supported

## Platform Requirements

### Desktop
- **Linux**: X11 or Wayland, ADB in PATH
- **macOS**: ADB via Homebrew (`brew install android-platform-tools`)
- **Windows**: ADB via Android SDK Platform Tools

### Android
- **Minimum SDK**: 26 (Android 8.0)
- **Target SDK**: 34 (Android 14)
- **Required Permissions**:
  - USB Debugging (for USB mode)
  - Screen Recording (for mirroring)
  - Notification permission (Android 13+)

## Known Issues

### Universal
- Mirror-view control is injected on-device via `InputManager.injectInputEvent()`; the CLI (`openmirror input`) still runs the on-device `input` command over ADB (~50-100ms latency)
- Input injection requires `INJECT_EVENTS`; failed injections are dropped; logged when the injector is unavailable or throws (logcat tag `OpenMirrorInput`)
- Scroll is an `ACTION_SCROLL` axis event injected at the device's last touch position

### Samsung
- No known issues

### Pixel
- Not yet tested

### OnePlus
- Not yet tested

## Mirror View Display Notes (D7 validation)

- **DPR (Chromium/Linux verified):** 100 / 125 / 150 / 200% — canvas backing matches CSS×DPR exactly, no canvas↔bezel seams; touch payloads are CSS-based (DPR-independent).
- **Rounded-corner hit-testing:** the frame's `border-radius` clips pointer events at the outermost corner pixels (they are not device screen) — taps land ~16px inset from a corner; exact-corner math is covered by Rust unit tests (`test_map_touch_corners_and_center`).
- **Toolbar overlap:** the auto-hide session toolbar spans the frame's top ~32px while visible; taps there reach the toolbar until it hides (3s inactivity).
- **Not yet verified:** macOS/Windows display paths (CI builds and unit-tests all 3 OSes via `.github/workflows/build.yml`, but no GUI/display automation runs off Linux) and physical-device input (`getevent`) — manual evidence gaps.

## Latency (M10 stage measurements)

Per-stage host-side measurements for the Mirror View pipeline (Mirror_View_Plan U3), compared against the Phase 10 latency budget in `Implementation_Plan` ("Latency Budget (Target for v1.0)"). The **Target** column in the budget table holds Phase 10 values — targets, never measurements. Status markers used below:

- **measured** — real `cargo bench` output from the two tables below, on this host only
- **pending device** — the real-path number requires a device run
- **pending** — no number yet, blocked on the prerequisite named in the cell
- **not measured** — nothing collected (needs a live display)

Every host number is a lower bound for its stage: loopback transports and single-stage timings exclude device work and USB/WiFi RTT. No end-to-end figure is claimed until a device smoke run fills the pending rows in.

**Environment (2026-10-08, full run):** Fedora Linux 44, x86_64, AMD Ryzen 5 3550H (8 cores), 7.5 GB RAM, rustc 1.98.1; GPU adapter: NVIDIA GeForce GTX 1650 (discrete, Vulkan); frame: 1920×1080.

**Power / load context:** both benches now print power state and loadavg on their `environment:` line, so every run is attributable instead of assumed. The tabulated runs were **AC** — power state and host load are the dominant run-to-run variables on this laptop-class host, not code changes:

- **battery re-run** (same host, not tabulated): `wire_decode_pframe` P50 +51%, `video_decrypt_pframe` P50 +55%, loopback transports +30–35%, `receive_path` rows matched the AC runs; desktop `gpu_convert` min 19.97 / P50 21.198 ms, `rgba_base64_encode` P50 9.07 ms.
- **AC re-run under load** (2026-10-08, desktop apps running on this host): the core full run at `power: AC | loadavg: 17.74 8.86 4.13` — `receive_path_pframe` P50 0.115 ms, `receive_path_keyframe` P50 1.592 ms, QUIC loopback P50 0.281 ms; the desktop full run at `power: AC | loadavg: 21.65 11.83 5.52` — `gpu_convert` P50 36.673 ms (min 22.364), `rgba_base64_encode` P50 11.243 ms. Uniformly above the tabulated runs; every conclusion below unchanged.

**Reproduce** (from the workspace root):

```bash
# Full mode — produced the tables below (plus the composed cross-check table)
cargo bench -p openmirror-core --bench latency
cargo bench -p openmirror-desktop --bench latency

# Quick mode
cargo bench -p openmirror-core --bench latency -- --quick
cargo bench -p openmirror-desktop --bench latency -- --quick
```

**What CI runs:** the core quick bench only (`.github/workflows/test.yml`, weekly schedule + push to main). The desktop bench is **local-only**: the CI runner image ships no GTK/WebKit, and no CI job has ever compiled `openmirror-desktop` on a runner (verified via the runner-image package list and `gh run` logs) — it is run manually with the full-mode command above. On a machine where the GPU path is unavailable, the desktop bench prints `SKIPPED` for the gpu row — that is not a failure.

### Measured — core receive path (n = 2000, loopback n = 500)

Synthetic payloads: P-frame 32 KiB (~8 Mbps @ 30 fps average), keyframe 256 KiB (every 30th frame); frames are real AEAD ciphertext produced by the product `encrypt()`.

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| wire_decode_pframe | P-frame 32 KiB | 2000 | 0.036 | 0.037 | 0.055 | 0.126 |
| wire_decode_keyframe | keyframe 256 KiB | 2000 | 0.291 | 0.297 | 0.460 | 0.709 |
| video_decrypt_pframe | P-frame 32 KiB | 2000 | 0.022 | 0.022 | 0.026 | 0.036 |
| video_decrypt_keyframe | keyframe 256 KiB | 2000 | 0.177 | 0.179 | 0.223 | 0.524 |
| receive_path_pframe | P-frame 32 KiB | 2000 | 0.077 | 0.092 | 0.097 | 0.121 |
| receive_path_keyframe | keyframe 256 KiB | 2000 | 0.974 | 1.093 | 1.620 | 3.492 |
| tcp_loopback_one_way | P-frame 32 KiB on 127.0.0.1 | 500 | 0.020 | 0.026 | 0.034 | 0.069 |
| quic_loopback_one_way | P-frame 32 KiB on 127.0.0.1 | 500 | 0.106 | 0.140 | 0.177 | 0.366 |

- `receive_path` composes wire decode + AEAD decrypt + replay guard — the full host-side receive cost per frame. The rows are noisy, so every number is attributed to its run: **`receive_path_pframe`** — P50 **0.092 ms in the tabulated full run** vs **0.059 ms in a `--quick` re-run** (≈36% apart — the rough ±35% run-to-run band for these rows); **`receive_path_keyframe`** — P50 **1.093 ms in the tabulated full run** vs **1.07–1.24 ms across same-day full-mode re-runs**.
- Why `receive_path_keyframe` reads ~2.3× the sum of its two standalone rows (1.093 vs 0.297 + 0.179): **allocation state between the calls, not composition glue** — the bench now ends with a *composed cross-check* (sub-timers from the same composed iterations) whose parts sum to the total: from an earlier same-day full re-run (**not** the tabulated run) decode 0.452 + decrypt 0.626 = 1.079 vs total 1.070 (within 0.01 ms); from the load-recorded AC re-run (Power/load context above) 0.564 + 0.983 = 1.547 vs 1.592 keyframe (within ~3%), and 0.068 + 0.040 = 0.108 vs 0.115 pframe (within ~6% of the rounded figures). An isolated decrypt reuses two warm buffers in a tight loop; inside the composed path the decoded 256 KiB frame stays live across decrypt, so those buffers land on fresh pages instead — consistent with fresh-page allocation on a loaded box (the bench collects no fault counters, so no fault counts are claimed). The composed row is what the product actually pays per frame — the parts sum is not an achievable floor.
- Loopback transports are **lower bounds** (127.0.0.1, lockstep 1-byte ack pacing): they measure code cost, not real USB/WiFi RTT.

### Measured — desktop render stages (1080p frame)

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| gpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 + readback | 200 | 14.549 | 15.763 | 18.028 | 23.596 |
| rgba_base64_encode | 1080p RGBA 8.3 MB → 11.1 MB | 2000 | 5.629 | 6.498 | 8.068 | 10.665 |
| frame_queue_push_pop | 1080p frame handle (no pixel copy) | 2000 | 0.000 | 0.000 | 0.000 | 0.000 |

- `gpu_convert` measures the production call (`render/mod.rs` → `GpuConvert::convert`): a synchronous CPU→GPU→CPU round trip (NV12 upload → compute → `map_async` readback) — the readback the current pipeline pays before base64/Tauri emit. **AC full runs: P50 15.5–15.8 ms; battery and loaded-AC re-run numbers: see the Power/load context section above — power state and host load are the dominant variable on this laptop-class host, and every run is over the 3 ms "GPU upload + render" budget on this box.** Compute vs. readback was not decomposed, but this is the top optimization candidate, not a regression.
- `rgba_base64_encode` is the exact per-frame expression in `Renderer::render_frame`. AC full runs: P50 6.5 / 6.6 / 8.6 ms (three runs, run-to-run CPU variance; two of three ≈ 6.5); battery and loaded-AC re-run numbers: see the Power/load context section above.
- `frame_queue_push_pop` prints 0.000 ms — sub-microsecond handle moves (no pixel copy).

### Stage budget status (Phase 10 targets vs. measurement)

| Stage | Target (Phase 10) | Status |
|---|---|---|
| Capture → Encode | 5 ms | **pending device** — Android MediaCodec, needs device run |
| Encode → Transport write | 2 ms | **pending device** |
| Transport (USB) | 1 ms | **measured (host lower bound)**: TCP loopback P50 0.026 ms — real USB path **pending device** |
| Transport (QUIC WiFi) | 20–40 ms | **measured (host lower bound)**: QUIC loopback P50 0.140 ms — real WiFi RTT **pending device** |
| Decrypt + decode | 4 ms | decrypt **measured** (P50 0.022 ms P-frame / 0.179 ms keyframe); H.264 decode **pending** — ffmpeg-feature build against a real bitstream |
| GPU upload + render | 3 ms | convert **measured**: P50 15.763 ms incl. readback — over the 3 ms budget (see above); Tauri emit + WebView canvas draw **not measured** (needs a live display) |
| Total P50 | USB ≤ 15 ms / WiFi ≤ 55 ms | **pending device smoke run** — not claimed |

**Host-leg arithmetic (finding, not regression):** the two measured desktop host legs alone already exceed the USB total target before any device leg is counted — `gpu_convert` P50 15.763 ms + `rgba_base64_encode` P50 6.498 ms ≈ **22.3 ms vs the ≤ 15 ms USB Total P50**, with capture → encode → transport → decrypt still **pending device** on top. And `rgba_base64_encode` maps to **no row** in the budget above: it sits outside every named stage — an unbudgeted legacy emit path, the frame-pipeline base64 debt `Mirror_View_Plan` already tracks ("known debt — tracked, out of scope here") — not work the 15 ms budget ever covered.

## OBS / Streaming Capture (U4)

The capture-card replacement story (PRD persona: Windows + OBS + ~$150 Elgato capture card): mirror the phone in OpenMirror, then have OBS **window-capture the OpenMirror main window** and stream/record that. The card and its USB hop disappear; the OpenMirror window is the source.

### Setup

1. Start a mirror session as usual (USB or WiFi).
2. In OBS, add a **Window Capture** source and pick the window titled **`OpenMirror`** — the title comes from `crates/desktop/tauri.conf.json` (`app.windows[0].title`; same file creates the window at 1280×720 by default).
3. Choose a capture size from the toolbar's **Window size** menu (U2 presets — menu labels and `plugin:window|set_size` calls pinned in `crates/desktop/tests/flows/u2-controls.spec.ts`; the 720p/1080p presets exist for exactly this "clean capture dims — feeds the OBS story" purpose per the comment in `SessionView.tsx`):
   - **720p — 1280×720** / **1080p — 1920×1080** — clean 16:9 window dims; set the OBS canvas to match.
   - **Fit to device — 1:1** — sizes the window so the device frame renders at 1:1 native scale (`SessionView.tsx` fit path); the **frame region — not the window — carries the exact device aspect ratio** (the window still includes the sidebar/padding chrome — see the purity note below); needs a live frame — the menu item is honestly disabled until one arrives (`windowFitDisabledReason` in `Toolbar.tsx`).
4. Keep the window **windowed**. F11 toggles element-fullscreen on the session view (`SessionView.tsx`, HF finding 12); what a Window Capture source sees of a fullscreened element is **guidance only — untested here**.
5. The session toolbar **auto-hides after 3 s** of inactivity (`SessionView.tsx`: `setTimeout(() => setToolbarVisible(false), 3000)`), so its buttons don't sit in the capture; pointer activity brings it back.

### Capture purity: F4.10 covers the in-app path, not OBS

PRD F4.10 (screenshots contain the device frame only) is guaranteed for the **in-app** capture path, pinned by tests:

- **Screenshot** — `Renderer::screenshot` encodes the decoded device frame at exactly `frame_w × frame_h`; the WebView presentation (backdrop / bezel / scale) is never an input to the encoder. Pinned by `test_screenshot_png_dims_match_frame_dims` and `test_screenshot_dims_chain_nv12_to_png` (`crates/desktop/src/render/mod.rs`).

**OBS window capture is a different path and F4.10 does not apply to it.** The source captures the whole window — the sidebar and topbar flanking the session view (`App.tsx` `Layout`), the backdrop, and the overlays that survive the toolbar auto-hide (persistent status chip, bottom-left of the mirror area — `SessionView.tsx`; the chip surviving auto-hide is pinned in `crates/desktop/tests/flows/hf-findings.spec.ts`). Near-pure option: use the OBS source's crop/region controls to cut everything but the device frame (guidance — OBS's crop behavior is untested here). A chrome-free **detached video window** — a video-only surface with no sidebar/backdrop/chip at all — is **deferred** pending a frame-id demux ADR (`Mirror_View_Plan` U4).

### Performance

Window-capturing the main window adds no capture-card hop — OBS reads window pixels on the host, where the [Latency (M10 stage measurements)](#latency-m10-stage-measurements) section holds the measured host-stage numbers and the `pending device` device legs. Nothing in this section measures OBS's own capture/encode cost.

### Pending verification

This box has no OBS and no Windows: every OBS-behavior and Windows-compositor statement above (source selection by title, crop/region behavior, what window capture sees of a fullscreened element) is **guidance, pending user verification** — none is derivable from our code. The configured window title is `OpenMirror`; whether that exact string is what OBS's picker shows on Windows (compositor suffixes, WebView2) is **unverified**.

## Testing Your Device

1. Connect device via USB
2. Run `openmirror devices` to verify connection
3. Run `openmirror --diagnostics` for detailed info
4. Report issues at https://github.com/openmirror/openmirror/issues
