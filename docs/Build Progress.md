# OpenMirror Build Progress

## Objective
End-to-end video streaming: Android device → desktop wgpu canvas. Phase 1–3 alignment.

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

## Current Blocker

### Specta build failure
```
error[E0658]: use of unstable library feature `debug_closure_helpers`
  → specta-2.0.0-rc.25/src/datatype/attributes.rs:178:29
```

- **Root cause**: `specta` 2.0.0-rc.25 uses `fmt::from_fn` gated by `debug_closure_helpers`, unstable on Rust 1.88.0–1.89.0
- **Fix attempt 1**: `channel = "1.89.0"` → feature still unstable
- **Fix attempt 2**: Downgrade to `specta = "=2.0.0-rc.21"` + `specta-typescript = "0.0.11"` — build not yet tested
- Likely stabilized in Rust 1.90.0 (releases ≈July 16, 2026)

### Current toolchain config
- `rust-toolchain.toml`: `channel = "1.88.0"`, `specta = "=2.0.0-rc.21"`, `tauri-specta = "=2.0.0-rc.21"`, `specta-typescript = "0.0.11"`

## Next Steps
1. Build: `cargo build -p openmirror-desktop 2>&1`
2. If build passes: `npm run build && WINIT_UNIX_BACKEND=x11 GDK_BACKEND=x11 RUST_LOG=openmirror=debug cargo run -p openmirror-desktop`
3. If rc.21 API mismatch: adjust code or bump to nightly toolchain
