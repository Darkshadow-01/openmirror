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
- Input injection uses a shell-UID helper launched over ADB (`app_process`) because `INJECT_EVENTS` is signature-level and not grantable to sideloaded apps. The app forwards already-decrypted, SAS-trusted control events to the helper over per-deployment token-authenticated loopback IPC (`127.0.0.1`); the desktop↔device transport remains E2E encrypted. Events are dropped and logged under `OpenMirrorInput` / `OpenMirrorInjector` if the helper is unavailable or injection throws. Desktop key forwarding now carries Android meta-state modifiers (including lock bits) and single-scalar characters, forwards repeats as repeated Down events, falls back to bounded UTF-8 text for unmapped printable keys, commits IME composition text through `send_text` (≤4,096 bytes), and never leaks desktop UI shortcuts; held keys are flushed on focus loss/chords. Hardware verification of modifier chords, key repeat, and non-ASCII/Unicode text injection over USB and LAN is still pending.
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
- **Native wgpu surface (Phase 4 #71/#88, opt-in):** `OPENMIRROR_NATIVE_SURFACE=1` (`1`/`true`/`yes` only, case-insensitive — other values keep the fallback; pinned by `env_flag_only_explicit_opt_in_enables`) selects the native NV12 wgpu compositor/present path; layout (Fit/Native/Integer + bezel), `SurfaceRect` validation, offscreen compositor pixel output, and Wayland/KDE subsurface alignment math (`align_subsurface`, DPR scaling, clamping) are unit-tested headless. Any surface create or present failure falls back to the `frame://` path inside `Renderer::render_frame`. The actual dedicated Wayland `wl_subsurface`/child surface and live presentation on KDE/Kinoite remain **pending device/display verification** — until then the default stays on the proven `frame://` Canvas2D fallback, and the opt-in target is the shared Tauri toplevel (it will paint over the WebView).
- **Hardware decode (Phase 4 #71/#88, `ffmpeg` feature):** `OPENMIRROR_HW_DECODE=off` (also `0`/`false`/`no`) forces the software decoder; unset tries the platform decoders (`h264_vaapi`/`h264_vdpau`/`h264_nvdec`, `h264_d3d11va`/`h264_dxva2`/`h264_cuvid`, `h264_videotoolbox`) and falls back per candidate, then per frame: a HW decode or `av_hwframe_transfer_data` failure switches the decoder to software and drops only that frame (the fresh software decoder recovers at the next keyframe). The decoder gate and software-fallback tests run on this host; **real HW decode output is pending a host/device with an H.264 HW profile** — this host's VAAPI (AMD Vega 8 / Mesa) exposes no H.264 profile and the NVIDIA VAAPI driver fails to initialize. With no wgpu adapter at all, CPU NV12→RGBA conversion (`cpu_convert`) keeps the `frame://` canvas path painting instead of erroring every frame.
- **Not yet verified:** macOS/Windows display paths (CI builds and unit-tests all 3 OSes via `.github/workflows/build.yml`, but no GUI/display automation runs off Linux) and physical-device input (`getevent`) — manual evidence gaps.

## Latency (M10 stage measurements)

Per-stage host-side measurements for the Mirror View pipeline (Mirror_View_Plan U3), compared against the Phase 10 latency budget in `Implementation_Plan` ("Latency Budget (Target for v1.0)"). The **Target** column in the budget table holds Phase 10 values — targets, never measurements. The 2026-12-24 host-only hardware-smoke verification record (including the full command/evidence results and pending row statuses) is in [PHASE_2_HARDWARE_SMOKE_RESULTS.md](PHASE_2_HARDWARE_SMOKE_RESULTS.md). Status markers used below:

- **measured** — real `cargo bench` output from the two tables below, on this host only
- **pending device** — the real-path number requires a device run
- **pending** — no number yet, blocked on the prerequisite named in the cell
- **not measured** — nothing collected (needs a live display)

Every host number is a lower bound for its stage: loopback transports and single-stage timings exclude device work and USB RTT. No end-to-end figure is claimed until a device smoke run fills the pending rows in.

**Environment (2026-10-08, full run):** Fedora Linux 44, x86_64, AMD Ryzen 5 3550H (8 cores), 7.5 GB RAM, rustc 1.98.1; GPU adapter: NVIDIA GeForce GTX 1650 (discrete, Vulkan); frame: 1920×1080.

**Power / load context:** both benches now print power state and loadavg on their `environment:` line, so every run is attributable instead of assumed. The tabulated runs were **AC** — power state and host load are the dominant run-to-run variables on this laptop-class host, not code changes:

- **battery re-run** (same host, not tabulated): `wire_decode_pframe` P50 +51%, `video_decrypt_pframe` P50 +55%, loopback transports +30–35%, `receive_path` rows matched the AC runs; desktop `gpu_convert` min 19.97 / P50 21.198 ms (the old `rgba_base64_encode` row from that historical run was removed from the bench in #88).
- **AC re-run under load** (2026-10-08, desktop apps running on this host): the core full run at `power: AC | loadavg: 17.74 8.86 4.13` — `receive_path_pframe` P50 0.115 ms, `receive_path_keyframe` P50 1.592 ms; the desktop full run at `power: AC | loadavg: 21.65 11.83 5.52` — `gpu_convert` P50 36.673 ms (min 22.364) (old `rgba_base64_encode` historical row: P50 11.243 ms, since removed from the bench by #88). Uniformly above the tabulated runs; every conclusion below unchanged.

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

### Measured — desktop render stages (1080p frame, #88 re-run 2026-12-23)

Run under concurrent build load (`loadavg 24.65`), see environment note below; the 2026-10-08 AC run was `gpu_convert` P50 15.763 ms (min 14.549). A second 2026-12-23 run under `loadavg 27.37` read `gpu_convert` P50 10.086 ms (min 6.239), `surface_composite` P50 2.838 ms, `cpu_convert` P50 18.961 ms — load is the dominant variable.

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| gpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 + readback | 200 | 6.371 | 12.207 | 21.231 | 40.255 |
| surface_composite_nv12 (#71) | 1080p NV12 upload → GPU composite → GPU wait (offscreen, no present) | 200 | 2.181 | 6.567 | 17.257 | 25.579 |
| cpu_convert_nv12_to_rgba (#88) | 1080p NV12 → RGBA8 (`std::thread::scope`, no GPU) | 2000 | 5.683 | 16.352 | 37.075 | 264.277 |
| frame_queue_push_pop | 1080p frame handle (no pixel copy) | 2000 | 0.001 | 0.001 | 0.002 | 0.049 |

- `gpu_convert` measures the production call (`render/mod.rs` → `GpuConvert::convert`): a synchronous CPU→GPU→CPU round trip (NV12 upload → compute → `map_async` readback) — the readback the default `frame://` fallback still pays. **2026-10-08 AC full runs: P50 15.5–15.8 ms; 2026-12-23 loaded full runs: P50 10.086–12.207 ms; battery and loaded-AC re-runs: see the Power/load context above — power state and host load are the dominant variable on this laptop-class host, and every GPU-path run is over the 3 ms "GPU upload + render" budget on this box.** Compute vs. readback was not decomposed.
- `cpu_convert_nv12_to_rgba` is the #88 software fallback (`render/gpu_convert.rs::cpu_convert`), used only when no wgpu adapter is usable so the `frame://` canvas path paints instead of failing. Its P50 (16.352 ms run 1 / 18.961 ms run 2) is above the GPU path — it is a correctness/fallback path, not a latency win.
- `rgba_base64_encode` was **removed from the bench in #88**: Track C's frame pull (`frame:` scheme + `frame://` slot fetch) removed the per-frame base64/JSON emit, so that former 6.5 ms unbudgeted host leg no longer exists in the shipped pipeline. The remaining default-fallback host legs are NV12→RGBA conversion + WebView `frame:` fetch/`putImageData` (the latter still not measured — needs a live display).
- `frame_queue_push_pop` prints ~0.001–0.002 ms — sub-microsecond handle moves (no pixel copy).

### 2026-12-24 host-only verification re-run (#89)

Full mode on the same host (Fedora Linux 45, AMD Ryzen 5 3550H, NVIDIA GeForce GTX 1650 Vulkan, AC; core loadavg `14.62 18.41 18.72`, desktop loadavg `15.94 17.88 18.27`):

| Stage (measured) | Payload | n | min (ms) | P50 (ms) | P95 (ms) | max (ms) |
|---|---|---:|---:|---:|---:|---:|
| wire_decode_pframe | P-frame 32 KiB | 2000 | 0.045 | 0.074 | 0.090 | 0.134 |
| wire_decode_keyframe | keyframe 256 KiB | 2000 | 0.292 | 0.428 | 0.640 | 1.184 |
| video_decrypt_pframe | P-frame 32 KiB | 2000 | 0.022 | 0.026 | 0.035 | 0.187 |
| video_decrypt_keyframe | keyframe 256 KiB | 2000 | 0.181 | 0.220 | 0.322 | 0.884 |
| receive_path_pframe | P-frame 32 KiB | 2000 | 0.085 | 0.097 | 0.128 | 0.407 |
| receive_path_keyframe | keyframe 256 KiB | 2000 | 0.820 | 1.338 | 1.783 | 2.773 |
| tcp_loopback_one_way | P-frame 32 KiB on 127.0.0.1 | 500 | 0.025 | 0.033 | 0.047 | 0.473 |
| gpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 + readback | 200 | 4.742 | 6.621 | 8.968 | 12.781 |
| surface_composite_nv12 | 1080p NV12 upload → GPU composite → GPU wait (offscreen) | 200 | 1.252 | 1.784 | 2.746 | 3.300 |
| cpu_convert_nv12_to_rgba | 1080p NV12 → RGBA8 (std threads, no GPU) | 2000 | 3.869 | 7.427 | 10.531 | 19.223 |
| frame_queue_push_pop | 1080p frame handle (no pixel copy) | 2000 | 0.000 | 0.000 | 0.000 | 0.001 |

Composed cross-check P50: P-frame decode 0.071 + decrypt 0.027 = 0.098 vs total 0.097 ms; keyframe 0.626 + 0.708 = 1.333 vs total 1.338 ms. Desktop bench process RSS after stages: VmRSS 120,696 kB, VmHWM 461,500 kB (harness only, not full Tauri/WebView app). Present/display latency, WebView `putImageData`, capture/encode, device decode, and real USB/Wi-Fi transport remain **pending device/display**. No end-to-end figure is claimed.

### Stage budget status (Phase 10 targets vs. measurement)

| Stage | Target (Phase 10) | Status |
|---|---|---|
| Capture → Encode | 5 ms | **pending device** — Android MediaCodec, needs device run |
| Encode → Transport write | 2 ms | **pending device** |
| Transport (USB) | 1 ms | **measured (host lower bound)**: TCP loopback P50 0.026–0.033 ms — real USB path **pending device** |
| Decrypt + decode | 4 ms | decrypt **measured** (P50 0.022–0.026 ms P-frame / 0.179–0.220 ms keyframe); H.264 decode **pending** — real bitstream/device (software fallback tested via ffmpeg feature on hosts whose FFmpeg build includes H.264; this host's Flatpak SDK build has `--disable-decoder=h264`) |
| GPU upload + render | 3 ms | native offscreen composite **measured**: P50 1.8–6.6 ms across runs (2026-12-24: 1.784 ms at loadavg 15.9; earlier loaded runs 2.6–6.6 ms); default fallback convert **measured**: GPU P50 6.6–12.2 ms incl. readback (15.763 ms on 2026-10-08) / CPU fallback P50 7.4–19.0 ms — over the 3 ms budget on this box (see above); WebView `frame:` fetch + `putImageData` **not measured** (needs a live display) |
| Total P50 | USB ≤ 15 ms | **pending device smoke run** — not claimed |

**Host-leg arithmetic (finding, not regression):** with base64/JSON emit removed by Track C, the remaining measured default-`frame://` host leg is `gpu_convert` P50 6.6–12.2 ms across 2026-12-23/24 runs (15.763 ms 2026-10-08) — by itself ~2/5–4/5 of the ≤ 15 ms USB Total P50, before capture → encode → transport → decrypt → WebView draw (still **pending device/display**) are counted. The opt-in native surface replaces that host leg with offscreen NV12→GPU composite P50 1.8–6.6 ms (no readback) when `OPENMIRROR_NATIVE_SURFACE=1`.

### Native GPU surface (#71/#88) — measured host stages vs pending device

`crates/desktop/benches/latency.rs` times the Phase 4 native path stage: NV12 plane upload → wgpu surface compositor (bezel/scale) → GPU wait, **offscreen, no present**, against the `GPU upload + render` 3 ms budget. When the native surface is active it replaces the default `frame://` fallback legs (`gpu_convert` readback + WebView canvas pull); no base64/JSON emit exists on either path since Track C.

Bench output for this host (full mode, 200 GPU samples): 2026-12-24 run at `loadavg 15.94 17.88 18.27` read NV12 upload → GPU composite → GPU wait P50 **1.784 ms** (min 1.252, P95 2.746, max 3.300; gpu_convert P50 6.621 ms, cpu_convert P50 7.427 ms); 2026-12-23 run at `loadavg 24.65` read P50 **6.567 ms** (min 2.181, P95 17.257, max 25.579); a same-session run at `loadavg 27.37` read P50 **2.838 ms** (min 1.804, P95 6.266, max 10.590); earlier 2026-12-20 run at `loadavg 25.55` read P50 **2.617 ms** (min 1.962, P95 5.086, max 12.793). Present/display latency is **not** in this number (offscreen target only).

| Target | Goal | Measurement status on this host |
|---|---|---|
| Native surface composite stage | ≤ 3 ms (GPU upload + render) | **measured (offscreen)**: P50 1.8–6.6 ms across runs on NVIDIA GeForce GTX 1650 (Vulkan); present/display latency **pending display** |
| End-to-end P50 — USB | ≤ 15 ms | **pending device** — capture/encode/USB transport/decrypt/HW decode not measured |
| End-to-end P50 — LAN | ≤ 55 ms | **pending device** — QUIC/WiFi hardware run not measured |
| Active RAM @1080p60 | ≤ 120 MB | **partial / not yet demonstrated**: bench process VmRSS 22,676–33,184 kB after full stages, VmHWM 454,436–459,828 kB peak; harness only — full Tauri/WebView app RSS is **pending display** |
| Hardware decode (VAAPI / D3D11VA / VideoToolbox) | replaces software decode | **gated + fallback implemented/tested, runtime pending device** — `OPENMIRROR_HW_DECODE=off` (`0`/`false`/`no`) forces the software decoder; a HW decode/transfer failure switches to software and drops only that frame until the next keyframe, even when the software retry fails on a mid-GOP packet. CI `build.yml` → `desktop-ffmpeg` compiles and runs `cargo test -p openmirror-desktop --features ffmpeg` on Ubuntu with distro ffmpeg dev libs (H.264 decoder tests run there). Locally, `cargo check` and linking against Flatpak SDK 26.08 FFmpeg 8 headers + libclang 22 pass; that SDK build disables H.264 (`--disable-decoder=h264`), so local H.264 decoder tests cannot run. Real HW decode remains **pending a host/device with an H.264 HW profile** — this host's VAAPI (AMD Vega 8) exposes no H.264 profile and the NVIDIA VAAPI driver fails to initialize |
| Wayland subsurface alignment (KDE/Kinoite) | dedicated aligned subsurface | **geometry measured/tested headless**; live `wl_subsurface` creation/presentation **pending display** (native path is opt-in via `OPENMIRROR_NATIVE_SURFACE=1`/`true`/`yes`; default `frame://` fallback stays — any surface create/present failure falls back inside `Renderer::render_frame`; no wgpu adapter falls back to CPU NV12→RGBA) |

**Bench environment / load note (2026-12-23):** Fedora Linux host, x86_64, AMD Ryzen 5 3550H (8 cores), NVIDIA GeForce GTX 1650 (discrete, Vulkan), `power: AC | loadavg: 24.65 33.19 30.97` (full mode n=200 GPU / 2000 CPU; concurrent build jobs on the host — a second run at `loadavg 27.37` is quoted above). The process reported VmRSS 22,676 kB after the full run with VmHWM 454,436 kB (second run: VmRSS 33,184 kB, VmHWM 459,828 kB; an earlier 2026-10-08 full run reported VmRSS 47,700 kB, VmHWM 394,232 kB). The harness RSS includes wgpu adapter/device initialization and measured harness allocations; it is not a full-app RSS claim and the ≤120 MB app target is not claimed from it.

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
