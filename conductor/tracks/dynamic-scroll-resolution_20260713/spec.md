# Track: Dynamic Scroll Resolution

## Overview

The `send_scroll` command currently uses hardcoded 1080p center coordinates (540x1200) for swipe-as-scroll substitution. This fails on devices with different resolutions (e.g. 720p, 1440p, tablets).

This track queries the device resolution via `adb shell wm size` at session start, caches it in `SessionState`, and uses it to calculate the correct scroll center coordinates.

## Functional Requirements

### FR-1: Resolution Query
- Add `adb shell wm size` parsing to `crates/core/src/transport/adb.rs`
- Parse output format: `Physical size: 1080x2400`
- Return `(u32, u32)` width/height tuple
- Return error if output cannot be parsed

### FR-2: Session State Cache
- Add `resolution: Mutex<Option<(u32, u32)>>` field to `SessionState`
- Add `set_resolution(serial, width, height)` and `get_resolution(serial)` methods
- Cache is populated once at session start

### FR-3: Session Start Integration
- When `start_session` is called, query device resolution
- Store result in `SessionState.resolution`
- If query fails, return error to caller (per fallback requirement)

### FR-4: Scroll Command Update
- Replace hardcoded `center_x = 540.0` / `center_y = 1200.0` with cached resolution
- Calculate center as `(width / 2.0, height / 2.0)`
- Return error if resolution not cached

## Non-Functional Requirements

### NFR-1: Performance
- Resolution query happens once per session, not per scroll event
- Query latency: < 100ms typical (ADB shell overhead)

### NFR-2: Compatibility
- Works with all Android devices supporting `wm size` command
- Handles both `Physical size` and `Override size` output formats

## Acceptance Criteria

- [ ] `adb shell wm size` output parsed correctly for standard formats
- [ ] Resolution cached in `SessionState` at session start
- [ ] `send_scroll` uses cached resolution for center coordinates
- [ ] Scroll works correctly on 720p, 1080p, 1440p, and tablet devices
- [ ] Error returned if resolution cannot be determined
- [ ] Unit test for `wm size` output parsing

## Out of Scope

- Dynamic resolution changes mid-session (rotation handling)
- Density-independent coordinate mapping
- Multi-monitor support
