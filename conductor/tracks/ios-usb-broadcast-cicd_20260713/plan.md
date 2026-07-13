# Implementation Plan: iOS USB + Broadcast Extension + CI/CD

## Phase 1: iOS USB Handshake (libimobiledevice)

- [ ] Task: Add libimobiledevice-sys bindings crate or dependency
    - [ ] Add `libimobiledevice` to Cargo.toml (check if existing binding crate exists)
    - [ ] Verify LGPL compliance and linking strategy
- [ ] Task: Implement lockdownd device pair
    - [ ] Create `ios/lockdownd.rs` module
    - [ ] Implement `lockdownd_client_new`, `lockdownd_pair`, `lockdownd_start_service`
    - [ ] Handle pair records and trust
- [ ] Task: Implement USB tunnel via usbmuxd
    - [ ] Replace stub `plist_handshake` in `crates/core/src/transport/usbmuxd.rs`
    - [ ] Wire lockdownd service start to usbmuxd connection
    - [ ] Handle device disconnect/reconnect
- [ ] Task: Add unit tests for lockdownd protocol
    - [ ] Test pair flow with mock
    - [ ] Test service start/stop
    - [ ] Test error handling (device locked, unsupported)
- [ ] Task: Conductor - User Manual Verification 'iOS USB Handshake' (Protocol in workflow.md)

## Phase 2: Broadcast Extension End-to-End

- [ ] Task: Implement desktop frame reader for Darwin socket
    - [ ] Create or extend iOS transport to read from IPC socket
    - [ ] Parse frame headers from extension
- [ ] Task: Wire frames to decoder and renderer
    - [ ] Connect frame reader output to existing H.264 decode pipeline
    - [ ] Verify frames render in session view
- [ ] Task: Manage connection lifecycle
    - [ ] Start/stop broadcast extension from desktop
    - [ ] Handle extension crashes and reconnection
- [ ] Task: Manual verification of frame flow
    - [ ] Test with real iOS device + broadcast extension
    - [ ] Verify latency and frame integrity
- [ ] Task: Conductor - User Manual Verification 'Broadcast Extension E2E' (Protocol in workflow.md)

## Phase 3: CI/CD Pipeline

- [ ] Task: Create GitHub Actions workflow file
    - [ ] Create `.github/workflows/ci.yml`
    - [ ] Set up ubuntu-latest runner
- [ ] Task: Add Rust toolchain setup
    - [ ] Install correct Rust version (pinned in rust-toolchain.toml)
    - [ ] Cache cargo registry and build artifacts
- [ ] Task: Add CI steps
    - [ ] `cargo fmt --check`
    - [ ] `cargo clippy --workspace -- -D warnings`
    - [ ] `cargo test --workspace`
    - [ ] `cargo audit`
- [ ] Task: Add desktop build step
    - [ ] Build Tauri desktop app on ubuntu
    - [ ] Verify no build failures
- [ ] Task: Configure triggers
    - [ ] Trigger on pull_request
    - [ ] Trigger on push to main
- [ ] Task: Conductor - User Manual Verification 'CI/CD Pipeline' (Protocol in workflow.md)
