# Build Progress

## Objective
End-to-end video streaming: Android device → desktop wgpu canvas. Phase 1–3 alignment.

## Completed Work

### ADB Integration (`crates/core/src/transport/adb.rs`)
- Device `RFCR90X7R5Z` detected after fixing ADB parsing (use `starts_with("List of devices")` instead of unconditional `.skip(1)`)
- `forward_port` Tauri command calls `adb::launch_app_process()` after port forward
- Dead code removal: `install_apk`, `check_server_installed`, `DeviceEvent`, `watch_devices`, `Display` impl — 223→165 LOC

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

### Ponytail Audit
- ~530 LOC dead code cut
- 7 deps removed from core `Cargo.toml` (`sqlx`, `keyring`, `dirs`, `serde_json`, `tracing`, `anyhow`, `thiserror`)
- 2 deps removed from desktop `Cargo.toml` (`anyhow`, `thiserror`)
- `db/` module (375 LOC) deleted
- `relay/` crate deleted (Phase 5 premature)
- `companion-apk/`, `BroadcastExtension/`, stale iOS `Sources/` dupes deleted
- Empty placeholder modules zeroed (`discovery/`, `video/` in core; `platform/`, `state/` in desktop)
- `start_session`, `get_fingerprint` Tauri commands removed
- `configure_decoder()`, `WgpuPipeline::resize()` dead functions removed
- `ThemeToggle.tsx` zeroed
- `settings.gradle.kts` fixed — removed `include(":companion-apk")`

### Diagnostics
- `tracing_subscriber::fmt().with_env_filter(...)` with fallback `openmirror=debug`
- All `tracing::*` calls tagged with `[diag]` prefix
- Reader task logs `capture_to_arrival_ms`
- `adb_integration.rs` ffprobe validation after stream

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
