# Plan: Dynamic Scroll Resolution

## Phase 1: ADB Resolution Query

- [x] Task: Add `get_device_resolution()` to `adb.rs`
    - [x] Call `adb shell wm size` via existing `shell()` function
    - [x] Parse `Physical size: WxH` format (regex or string split)
    - [x] Parse `Override size: WxH` as fallback
    - [x] Return `Result<(u32, u32), AdbError>`
- [x] Task: Add unit test for `wm size` parsing
    - [x] Test standard format: `Physical size: 1080x2400`
    - [x] Test override format: `Override size: 720x1280`
    - [x] Test invalid input returns error

## Phase 2: Session State Integration

- [x] Task: Add resolution field to `SessionState`
    - [x] Add `resolution: Mutex<Option<(u32, u32)>>` field
    - [x] Update `SessionState::new()` to initialize as `None`
- [x] Task: Add resolution methods to `SessionState`
    - [x] `set_resolution(&self, w: u32, h: u32)`
    - [x] `get_resolution(&self) -> Option<(u32, u32)>`
- [x] Task: Query resolution in `start_session`
    - [x] Call `get_device_resolution()` after connection
    - [x] Store result in `SessionState.resolution`
    - [x] Propagate error if query fails

## Phase 3: Scroll Command Update

- [x] Task: Update `send_scroll` to use cached resolution
    - [x] Read resolution from `SessionState`
    - [x] Calculate center: `(w as f32 / 2.0, h as f32 / 2.0)`
    - [x] Return error if resolution not cached
    - [x] Remove hardcoded `540.0` / `1200.0`

## Phase 4: Documentation & Cleanup

- [x] Task: Update `openmirror-gap-analysis.md`
    - [x] Mark scroll resolution as dynamic
- [x] Task: Update `validation-checklist.md`
    - [x] Add scroll test across resolutions
