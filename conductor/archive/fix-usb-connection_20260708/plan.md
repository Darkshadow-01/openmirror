# Implementation Plan: Fix USB Connection Failure

## Track: fix-usb-connection_20260708

## Phase 1: Diagnostics & Root Cause Identification

- [x] Task 1.1: Add comprehensive logging to desktop connection flow
    - [x] Add logging to `forward_port` command
    - [x] Add logging to `start_raw_session` retry loop
    - [x] Log connection attempts and failures

- [x] Task 1.2: Add logging to Android MirrorService
    - [x] Log service lifecycle events (onCreate, onStartCommand)
    - [x] Log SocketServer binding status
    - [x] Log client connection attempts

- [x] Task 1.3: Test connection with enhanced logging
    - [x] Run desktop app with RUST_LOG=debug
    - [x] Capture logcat from Android device
    - [x] Analyze logs to identify failure point

- [x] Task: Conductor - User Manual Verification 'Phase 1'

## Phase 2: Fix Identified Issues

- [x] Task 2.1: Implement fix based on root cause
    - [x] Increase timeout from 60s to 120s (user needs time to grant permission)
    - [x] Add exponential backoff for connection retries (1s, 2s, 4s)
    - [x] Improve diagnostic logging per attempt

- [x] Task 2.2: Add retry/backoff logic if needed
    - [x] Implement exponential backoff for connection retries
    - [x] Add timeout handling for service start

- [x] Task: Conductor - User Manual Verification 'Phase 2'

## Phase 3: Testing & Validation

- [ ] Task 3.1: Test USB connection end-to-end
    - [ ] Verify connection establishes within 5 seconds
    - [ ] Verify video frames are received
    - [ ] Verify no error messages displayed

- [ ] Task 3.2: Test edge cases
    - [ ] Test with device already connected
    - [ ] Test with permission denied
    - [ ] Test with multiple rapid connect/disconnect cycles

- [ ] Task 3.3: Update documentation
    - [ ] Update troubleshooting guide if needed
    - [ ] Document any known limitations

- [ ] Task: Conductor - User Manual Verification 'Phase 3'

## Dependencies Between Tasks
- Task 1.1 → Task 1.3 (need logging before testing)
- Task 1.2 → Task 1.3 (need logging before testing)
- Task 1.3 → Task 2.1 (need analysis before fix)
- Task 2.1 → Task 3.1 (need fix before testing)

## Testing Strategy
- Unit tests for any new diagnostic code
- Integration tests for connection flow
- Manual testing with physical Android device

## Estimated Effort
- Phase 1: 1-2 hours (diagnostics)
- Phase 2: 1-2 hours (fix implementation)
- Phase 3: 1 hour (testing)

## Phase: Review Fixes

- [x] Task: Apply review suggestions 6fa4f7c
