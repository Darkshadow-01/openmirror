# Plan: Dynamic Scroll Resolution

## Phase 1: ADB Resolution Query

- [ ] Task: Add `get_device_resolution()` to `adb.rs`
    - [ ] Call `adb shell wm size` via existing `shell()` function
    - [ ] Parse `Physical size: WxH` format (regex or string split)
    - [ ] Parse `Override size: WxH` as fallback
    - [ ] Return `Result<(u32, u32), AdbError>`
- [ ] Task: Add unit test for `wm size` parsing
    - [ ] Test standard format: `Physical size: 1080x2400`
    - [ ] Test override format: `Override size: 720x1280`
    - [ ] Test invalid input returns error

## Phase 2: Session State Integration

- [ ] Task: Add resolution field to `SessionState`
    - [ ] Add `resolution: Mutex<Option<(u32, u32)>>` field
    - [ ] Update `SessionState::new()` to initialize as `None`
- [ ] Task: Add resolution methods to `SessionState`
    - [ ] `set_resolution(&self, w: u32, h: u32)`
    - [ ] `get_resolution(&self) -> Option<(u32, u32)>`
- [ ] Task: Query resolution in `start_session`
    - [ ] Call `get_device_resolution()` after connection
    - [ ] Store result in `SessionState.resolution`
    - [ ] Propagate error if query fails

## Phase 3: Scroll Command Update

- [ ] Task: Update `send_scroll` to use cached resolution
    - [ ] Read resolution from `SessionState`
    - [ ] Calculate center: `(w as f32 / 2.0, h as f32 / 2.0)`
    - [ ] Return error if resolution not cached
    - [ ] Remove hardcoded `540.0` / `1200.0`

## Phase 4: Documentation & Cleanup

- [ ] Task: Update `openmirror-gap-analysis.md`
    - [ ] Mark scroll resolution as dynamic
- [ ] Task: Update `validation-checklist.md`
    - [ ] Add scroll test across resolutions
