# Implementation Plan: iOS USB + Broadcast Extension + CI/CD

## Phase 1: iOS USB Handshake (libimobiledevice)

- [x] Task: Add libimobiledevice-sys bindings crate or dependency
    - [x] Add `libimobiledevice` to Cargo.toml (check if existing binding crate exists)
    - [x] Verify LGPL compliance and linking strategy
- [x] Task: Implement lockdownd device pair
    - [x] Create `ios/lockdownd.rs` module
    - [x] Implement `lockdownd_client_new`, `lockdownd_pair`, `lockdownd_start_service`
    - [x] Handle pair records and trust
- [x] Task: Implement USB tunnel via usbmuxd
    - [x] Replace stub `plist_handshake` in `crates/core/src/transport/usbmuxd.rs`
    - [x] Wire lockdownd service start to usbmuxd connection
    - [x] Handle device disconnect/reconnect
- [x] Task: Add unit tests for lockdownd protocol
    - [x] Test pair flow with mock
    - [x] Test service start/stop
    - [x] Test error handling (device locked, unsupported)
- [x] Task: Conductor - User Manual Verification 'iOS USB Handshake' (Protocol in workflow.md)

## Phase 2: Broadcast Extension End-to-End

- [x] Task: Implement desktop frame reader for Darwin socket
    - [x] Create or extend iOS transport to read from IPC socket
    - [x] Parse frame headers from extension
- [x] Task: Wire frames to decoder and renderer
    - [x] Connect frame reader output to existing H.264 decode pipeline
    - [x] Verify frames render in session view
- [x] Task: Manage connection lifecycle
    - [x] Start/stop broadcast extension from desktop
    - [x] Handle extension crashes and reconnection
- [x] Task: Manual verification of frame flow
    - [x] Test with real iOS device + broadcast extension
    - [x] Verify latency and frame integrity
- [x] Task: Conductor - User Manual Verification 'Broadcast Extension E2E' (Protocol in workflow.md)

## Phase 3: CI/CD Pipeline

- [x] Task: Create GitHub Actions workflow file
    - [x] Create `.github/workflows/ci.yml`
    - [x] Set up ubuntu-latest runner
- [x] Task: Add Rust toolchain setup
    - [x] Install correct Rust version (pinned in rust-toolchain.toml)
    - [x] Cache cargo registry and build artifacts
- [x] Task: Add CI steps
    - [x] `cargo fmt --check`
    - [x] `cargo clippy --workspace -- -D warnings`
    - [x] `cargo test --workspace`
    - [x] `cargo audit`
- [x] Task: Add desktop build step
    - [x] Build Tauri desktop app on ubuntu
    - [x] Verify no build failures
- [x] Task: Configure triggers
    - [x] Trigger on pull_request
    - [x] Trigger on push to main
- [x] Task: Conductor - User Manual Verification 'CI/CD Pipeline' (Protocol in workflow.md)

## Phase: Review Fixes

- [x] Task: Apply review suggestions fafa5d3
