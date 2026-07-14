# Implementation Plan: Fix blank mirror with only Android nav bar visible

## Phase 1: Diagnostics & Root Cause
- [ ] Task: Add diagnostic logging to trace frame flow from transport → decoder → renderer
    - [ ] Log frame reception in reader task (seq, width, height, len)
    - [ ] Log decoder output (decoded frame dimensions, format)
    - [ ] Log render_frame calls and queue depth
    - [ ] Log JPEG encode success/failure
    - [ ] Log Tauri event emission
- [ ] Task: Test with Samsung device over USB and capture diagnostic output
- [ ] Task: Analyze logs to identify where frame flow stops

## Phase 2: Fix Root Cause
- [ ] Task: Fix identified issue (based on Phase 1 findings)
    - [ ] If decoder issue: fix NAL parsing or keyframe handling
    - [ ] If transport issue: fix connection or buffer handling
    - [ ] If render loop issue: fix frame queue or event emission
    - [ ] If canvas issue: fix frontend rendering

## Phase 3: Verification
- [ ] Task: Test fix with Samsung device over USB
- [ ] Task: Verify full screen content is visible (not just nav bar)
- [ ] Task: Verify frames update continuously after connection
- [ ] Task: Test with other Android devices to ensure no regression
- [ ] Task: Run `cargo test --workspace`
- [ ] Task: Run `cargo clippy --workspace -- -D warnings`

## Phase 4: Conductor - User Manual Verification 'Phase 3' (Protocol in workflow.md)
