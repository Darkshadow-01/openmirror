# Specification: Fix blank mirror with only Android nav bar visible

## Overview
When connecting to a Samsung device over USB (ADB), the mirror window shows only the Android system navigation bar (back, home, recents) at the bottom. The rest of the screen is blank/black. The image freezes on the first frame and does not update.

## Functional Requirements
- **FR-1:** Mirror window must render the full device screen content, not just the navigation bar overlay.
- **FR-2:** Video frames must decode and render continuously after initial connection.
- **FR-3:** The rendering pipeline must correctly handle the NV12→JPEG conversion for all frame regions.

## Non-Functional Requirements
- **NFR-1:** USB latency target ≤15ms must be maintained after fix.
- **NFR-2:** Fix must not break WiFi transport rendering.

## Acceptance Criteria
- [ ] Full device screen content is visible in mirror window (not just nav bar)
- [ ] Frames update continuously after connection
- [ ] No regression on WiFi transport
- [ ] `cargo test --workspace` passes
- [ ] `cargo clippy --workspace -- -D warnings` passes

## Out of Scope
- WiFi transport changes
- New encoding/decoding features
- iOS mirroring
