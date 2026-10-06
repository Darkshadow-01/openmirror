# OpenMirror Build Progress

## Objective
End-to-end video streaming: Android device → desktop wgpu canvas. Phase 1–5 alignment.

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
