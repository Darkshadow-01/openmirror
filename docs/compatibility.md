# Device Compatibility Matrix

## Tested Devices

| Device | Android | USB | Touch | Keyboard | Scroll | Notes |
|--------|---------|-----|-------|----------|--------|-------|
| Samsung Galaxy S23 | 14 | ✅ | ⚠️ | ⚠️ | ⚠️ | USB mirroring tested earlier; stock input injection not re-tested on this unit |
| OnePlus IV2201 | 13 | ✅ | ✅ | ✅ | ✅ | Stock retail device; shell-UID injector verified 2026-12-18 (tap opened a Settings sub-activity, BACK returned, scroll dispatched); modifier/repeat/Unicode text paths pending hardware smoke |
| Google Pixel 7 | 14 | 🔲 | 🔲 | 🔲 | 🔲 | Not yet tested |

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
- **Minimum SDK**: 23 (Android 6.0)
- **Target SDK**: 34 (Android 14)
- **Required Permissions**:
  - USB Debugging
  - Screen Recording (for mirroring)
  - Notification permission (Android 13+)

### Wireless ADB bootstrap (Android 11+)
- **Requires**: Android 11+ on the phone; desktop and phone on the same non-AP-isolated network; desktop `adb` with `adb pair` (current Android SDK Platform Tools).
- **Flow**: pair with the 6-digit code from **Wireless debugging → Pair device with pairing code**, connect over TCP using the **IP address & Port** from the **Wireless debugging** screen, then deploy/launch the server APK and proceed on the normal ADB-forwarded, E2E-encrypted session transport.
- **Limitations**: pairing is manual (no QR or mDNS port auto-discovery); pairing and connect ports differ and the pairing code expires when the pairing dialog closes; Android 10 and older remain USB-only. ADB's own control channel is unencrypted (as with USB ADB), while OpenMirror app traffic remains E2E encrypted. Failed pairing/connect attempts leave no OpenMirror trust state; the code is never logged or persisted. Revoke device-side pairing via **Forget** or by disabling Wireless debugging.

## Known Issues

### Universal
- Input injection uses a shell-UID helper launched over ADB (`app_process`) because `INJECT_EVENTS` is signature-level and not grantable to sideloaded apps. The app forwards already-decrypted, SAS-trusted control events to the helper over per-deployment token-authenticated loopback IPC (`127.0.0.1`); the desktop↔device transport remains E2E encrypted. Events are dropped and logged under `OpenMirrorInput` / `OpenMirrorInjector` if the helper is unavailable or injection throws. Keyboard events carry Android meta-state modifiers and repeat counts; character/text input is bounded to 4,096 UTF-8 bytes and injected as `ACTION_MULTIPLE`/`KEYCODE_UNKNOWN` text events without logging content. Hardware verification of modifier chords, key repeat, and non-ASCII/Unicode text injection is still pending.
- Scroll is an `ACTION_SCROLL` axis event injected at the device's last touch position

### Samsung
- No known issues

### Pixel
- Not yet tested

### OnePlus
- No known issues (stock-device injection verified on Android 13 via the shell-UID helper)

## Mirror View Display Notes (D7 validation)

- **DPR (Chromium/Linux verified):** 100 / 125 / 150 / 200% — canvas backing matches CSS×DPR exactly, no canvas↔bezel seams; touch payloads are CSS-based (DPR-independent).
- **Rounded-corner hit-testing:** the frame's `border-radius` clips pointer events at the outermost corner pixels (they are not device screen) — taps land ~16px inset from a corner; exact-corner math is covered by Rust unit tests (`test_map_touch_corners_and_center`).
- **Native wgpu surface (Phase 4 #71, opt-in):** `OPENMIRROR_NATIVE_SURFACE=1` selects the native NV12 wgpu compositor/present path; layout (Fit/Native/Integer + bezel), `SurfaceRect` validation, and Wayland/KDE subsurface alignment math (`align_subsurface`, DPR scaling, clamping) are unit-tested headless. The actual dedicated Wayland `wl_subsurface`/child surface, presentation on KDE/Kinoite, and hardware decode are **pending device/display verification** — until then the default stays on the proven `frame://` Canvas2D fallback, and the opt-in target is the shared Tauri toplevel (it will paint over the WebView).
- **Not yet verified:** macOS/Windows display paths (CI builds and unit-tests all 3 OSes via `.github/workflows/build.yml`, but no GUI/display automation runs off Linux) and physical-device input (`getevent`) — manual evidence gaps.

## Latency (M10 stage measurements)

Per-stage host-side measurements for the Mirror View pipeline (Mirror_View_Plan U3), compared against the Phase 10 latency budget in `Implementation_Plan` ("Latency Budget (Target for v1.0)"). The **Target** column in the budget table holds Phase 10 values — targets, never measurements. Status markers used below:

- **measured** — real `cargo bench` output from the two tables below, on this host only
- **pending device** — the real-path number requires a device run
- **pending** — no number yet, blocked on the prerequisite named in the cell
- **not measured** — nothing collected (needs a live display)

Every host number is a lower bound for its stage: loopback transports and single-stage timings exclude device work and USB RTT. No end-to-end figure is claimed until a device smoke run fills the pending rows in.

**Environment (2026-10-08, full run):** Fedora Linux 44, x86_64, AMD Ryzen 5 3550H (8 cores), 7.5 GB RAM, rustc 1.98.1; GPU adapter: NVIDIA GeForce GTX 1650 (discrete, Vulkan); frame: 1920×1080.

**Power / load context:** both benches now print power state and loadavg on their `environment:` line, so every run is attributable instead of assumed. The tabulated runs were **AC** — power state and host load are the dominant run-to-run variables on this laptop-class host, not code changes:

- **battery re-run** (same host, not tabulated): `wire_decode_pframe` P50 +51%, `video_decrypt_pframe` P50 +55%, loopback transports +30–35%, `receive_path` rows matched the AC runs; desktop `gpu_convert` min 19.97 / P50 21.198 ms, `rgba_base64_encode` P50 9.07 ms.
- **AC re-run under load** (2026-10-08, desktop apps running on this host): the core full run at `power: AC | loadavg: 17.74 8.86 4.13` — `receive_path_pframe` P50 0.115 ms, `receive_path_keyframe` P50 1.592 ms; the desktop full run at `power: AC | loadavg: 21.65 11.83 5.52` — `gpu_convert` P50 36.673 ms (min 22.364), `rgba_base64_encode` P50 11.243 ms. Uniformly above the tabulated runs; every conclusion below unchanged.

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
- Loopback transport is a **lower bound** (127.0.0.1, lockstep 1-byte ack pacing): it measures code cost, not real USB RTT.

### Measured — desktop render stages (1080p frame)

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| gpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 + readback | 200 | 14.549 | 15.763 | 18.028 | 23.596 |
| rgba_base64_encode | 1080p RGBA 8.3 MB → 11.1 MB | 2000 | 5.629 | 6.498 | 8.068 | 10.665 |
| frame_queue_push_pop | 1080p frame handle (no pixel copy) | 2000 | 0.000 | 0.000 | 0.000 | 0.000 |
| surface_composite_nv12 (#71) | 1080p NV12 upload → GPU composite → GPU wait (offscreen, no present) | 200 | 1.962 | 2.617 | 5.086 | 12.793 |

- `gpu_convert` measures the production call (`render/mod.rs` → `GpuConvert::convert`): a synchronous CPU→GPU→CPU round trip (NV12 upload → compute → `map_async` readback) — the readback the current pipeline pays before base64/Tauri emit. **AC full runs: P50 15.5–15.8 ms; battery and loaded-AC re-run numbers: see the Power/load context section above — power state and host load are the dominant variable on this laptop-class host, and every run is over the 3 ms "GPU upload + render" budget on this box.** Compute vs. readback was not decomposed, but this is the top optimization candidate, not a regression.
- `rgba_base64_encode` is the exact per-frame expression in `Renderer::render_frame`. AC full runs: P50 6.5 / 6.6 / 8.6 ms (three runs, run-to-run CPU variance; two of three ≈ 6.5); battery and loaded-AC re-run numbers: see the Power/load context section above.
- `frame_queue_push_pop` prints 0.000 ms — sub-microsecond handle moves (no pixel copy).

### Stage budget status (Phase 10 targets vs. measurement)

| Stage | Target (Phase 10) | Status |
|---|---|---|
| Capture → Encode | 5 ms | **pending device** — Android MediaCodec, needs device run |
| Encode → Transport write | 2 ms | **pending device** |
| Transport (USB) | 1 ms | **measured (host lower bound)**: TCP loopback P50 0.026 ms — real USB path **pending device** |
| Decrypt + decode | 4 ms | decrypt **measured** (P50 0.022 ms P-frame / 0.179 ms keyframe); H.264 decode **pending** — ffmpeg-feature build against a real bitstream |
| GPU upload + render | 3 ms | convert **measured**: P50 15.763 ms incl. readback — over the 3 ms budget (see above); Tauri emit + WebView canvas draw **not measured** (needs a live display) |
| Total P50 | USB ≤ 15 ms | **pending device smoke run** — not claimed |

**Host-leg arithmetic (finding, not regression):** the two measured desktop host legs alone already exceed the USB total target before any device leg is counted — `gpu_convert` P50 15.763 ms + `rgba_base64_encode` P50 6.498 ms ≈ **22.3 ms vs the ≤ 15 ms USB Total P50**, with capture → encode → transport → decrypt still **pending device** on top. And `rgba_base64_encode` maps to **no row** in the budget above: it sits outside every named stage — an unbudgeted legacy emit path, the frame-pipeline base64 debt `Mirror_View_Plan` already tracks ("known debt — tracked, out of scope here") — not work the 15 ms budget ever covered.

### Native GPU surface (#71) — measured host stages vs pending device

`crates/desktop/benches/latency.rs` now also times the Phase 4 native path stage: NV12 plane upload → wgpu surface compositor (bezel/scale) → GPU wait, **offscreen, no present**, against the `GPU upload + render` 3 ms budget. It replaces the legacy `gpu_convert` + `rgba_base64_encode` host legs when the native surface is active — no RGBA readback, no base64, no WebView canvas pull.

Bench output for the added stage on this host (full mode, 200 samples, 2026-12-20): NV12 upload → GPU composite → GPU wait P50 **2.617 ms** (min 1.962, P95 5.086, max 12.793). The same run's legacy fallback stages were `gpu_convert_nv12_to_rgba` P50 8.361 ms and `rgba_base64_encode` P50 11.985 ms (`loadavg 25.55`, other build jobs active), so the native path removes both from the host leg when active. Present/display latency is **not** in this number (offscreen target only).

| Target | Goal | Measurement status on this host |
|---|---|---|
| Native surface composite stage | ≤ 3 ms (GPU upload + render) | **measured (offscreen)**: P50 2.617 ms on NVIDIA GeForce GTX 1650 (Vulkan); present/display latency **pending display** |
| End-to-end P50 — USB | ≤ 15 ms | **pending device** — capture/encode/USB transport/decrypt/HW decode not measured |
| End-to-end P50 — LAN | ≤ 55 ms | **pending device** — QUIC/WiFi hardware run not measured |
| Active RAM @1080p60 | ≤ 120 MB | **partial / not yet demonstrated**: bench process VmRSS 47,700 kB (≈ 46.6 MiB) after full stages, VmHWM 394,232 kB peak (a `--quick` run read 122,280 kB VmRSS); harness only — full Tauri/WebView app RSS is **pending display** |
| Hardware decode (VAAPI / D3D11VA / VideoToolbox) | replaces software decode | **compiled/tested, runtime pending device** — CI `build.yml` → `desktop-ffmpeg` compiles and runs `cargo test -p openmirror-desktop --features ffmpeg` on Ubuntu with distro ffmpeg dev libs (also verified locally against Flatpak SDK 26.08 FFmpeg 8 headers); real hardware decode remains pending a device/host GPU run |
| Wayland subsurface alignment (KDE/Kinoite) | dedicated aligned subsurface | **geometry measured/tested headless**; live `wl_subsurface` creation/presentation **pending display** (native path is opt-in via `OPENMIRROR_NATIVE_SURFACE=1`; default `frame://` fallback stays) |

**Bench environment / load note:** Fedora Linux host, x86_64, AMD Ryzen 5 3550H (8 cores), NVIDIA GeForce GTX 1650 (discrete, Vulkan), `power: AC | loadavg: 25.55 21.08 19.46` (full mode n=200 GPU / 2000 CPU). The process reported VmRSS 47,700 kB (46.6 MiB) after the full run with VmHWM 394,232 kB (~385 MiB transient peak); an earlier `--quick` run reported VmRSS 122,280 kB, so harness RSS varies with mode/allocator state and the ≤120 MB app target is not claimed from it.. The bench process RSS includes the wgpu adapter/device initialization and measured harness allocations (and VmHWM includes transient peak allocations); it is not a full-app RSS claim.

## OBS / Streaming Capture (U4)

The capture-card replacement story (PRD persona: Windows + OBS + ~$150 Elgato capture card): mirror the phone in OpenMirror, then have OBS **window-capture the OpenMirror main window** and stream/record that. The card and its USB hop disappear; the OpenMirror window is the source.

### Setup

1. Start a mirror session as usual over USB.
2. In OBS, add a **Window Capture** source and pick the window titled **`OpenMirror`** — the title comes from `crates/desktop/tauri.conf.json` (`app.windows[0].title`; same file creates the window at 1280×720 by default).
3. Choose a capture size from the toolbar's **Window size** menu (U2 presets — menu labels and `plugin:window|set_size` calls pinned in `crates/desktop/tests/flows/u2-controls.spec.ts`):
   - **720p — 1280×720** / **1080p — 1920×1080** — clean 16:9 window dims; set the OBS canvas to match.
   - **Fit to device — 1:1** — sizes the window so the device frame renders at 1:1 native scale (`SessionView.tsx` fit path); the **frame region — not the window — carries the exact device aspect ratio** (the window still includes the surrounding surface chrome — see the purity note below); needs a live frame — the menu item is honestly disabled until one arrives.
4. Keep the window **windowed**. F11 toggles element-fullscreen on the session view (`SessionView.tsx`, HF finding 12); what a Window Capture source sees of a fullscreened element is **guidance only — untested here**.
5. The viewport-level dock stays visible; crop or avoid it in the capture source.

### Capture purity: F4.10 covers the in-app path, not OBS

PRD F4.10 (screenshots contain the device frame only) is guaranteed for the **in-app** capture path, pinned by tests:

- **Screenshot** — `Renderer::screenshot` encodes the decoded device frame at exactly `frame_w × frame_h`; the WebView presentation (backdrop / bezel / scale) is never an input to the encoder. Pinned by `test_screenshot_png_dims_match_frame_dims` and `test_screenshot_dims_chain_nv12_to_png` (`crates/desktop/src/render/mod.rs`).

**OBS window capture is a different path and F4.10 does not apply to it.** The source captures the whole window — the dock, backdrop, and status chip around the device frame. Near-pure option: use the OBS source's crop/region controls to cut everything but the device frame (guidance — OBS's crop behavior is untested here). A chrome-free **detached video window** — a video-only surface with no dock/backdrop/chip at all — is **deferred** pending a frame-id demux ADR (`Mirror_View_Plan` U4).

### Performance

Window-capturing the main window adds no capture-card hop — OBS reads window pixels on the host, where the [Latency (M10 stage measurements)](#latency-m10-stage-measurements) section holds the measured host-stage numbers and the `pending device` device legs. Nothing in this section measures OBS's own capture/encode cost.

### Pending verification

This box has no OBS and no Windows: every OBS-behavior and Windows-compositor statement above (source selection by title, crop/region behavior, what window capture sees of a fullscreened element) is **guidance, pending user verification** — none is derivable from our code. The configured window title is `OpenMirror`; whether that exact string is what OBS's picker shows on Windows (compositor suffixes, WebView2) is **unverified**.

## Testing Your Device

1. Connect device via USB with USB debugging enabled
2. Run `adb devices` to verify connection
3. Launch the desktop app and connect to the device
4. Report issues at https://github.com/openmirror/openmirror/issues
