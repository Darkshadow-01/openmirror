# Specification: iOS USB + Broadcast Extension + CI/CD

## Overview
Fix the iOS USB handshake stub, complete the broadcast extension end-to-end flow, and add a Linux CI/CD pipeline. This is a chore/bug fix track.

## Problem Statement
1. **iOS USB handshake** — `plist_handshake` in `usbmuxd.rs` is a simplified stub. No lockdownd integration. USB mirroring does not work.
2. **iOS broadcast extension** — Frames are sent via Darwin socket from the extension but the desktop app never reads them. No end-to-end flow.
3. **No CI/CD** — No GitHub Actions workflows. No automated builds, tests, or release pipeline.

## Scope

### In Scope
- Implement full lockdownd protocol using libimobiledevice bindings for iOS USB tunneling
- Wire broadcast extension frames end-to-end: extension → Darwin socket → desktop reader → decoder
- Add GitHub Actions workflow for Linux (ubuntu) that runs: fmt check, clippy, cargo test, cargo audit, desktop build

### Out of Scope
- Binary signing (deferred)
- macOS/Windows CI targets (deferred)
- iOS interactive control (Year 2)
- Audio passthrough

## Functional Requirements

### FR-1: iOS USB Handshake
- Use libimobiledevice lockdownd to perform device pair and service start
- Establish USB tunnel via usbmuxd for frame transport
- Handle device disconnect/reconnect gracefully
- Unit tests for lockdownd protocol steps

### FR-2: Broadcast Extension End-to-End
- Desktop reads frames from Darwin socket (or equivalent IPC)
- Frames are decoded and rendered in the session view
- Connection lifecycle managed (start, stop, error handling)
- Integration test or manual verification of frame flow

### FR-3: CI/CD Pipeline
- GitHub Actions workflow on ubuntu-latest
- Steps: cargo fmt --check, cargo clippy, cargo test --workspace, cargo audit
- Trigger on PR and push to main

## Non-Functional Requirements
- E2E encryption preserved on iOS USB path
- No new cloud dependencies
- libimobiledevice usage must comply with LGPL 2.1

## Acceptance Criteria
- [ ] `cargo test -p openmirror-core` passes with new lockdownd tests
- [ ] iOS USB handshake completes successfully on a real device
- [ ] Broadcast extension frames render on desktop
- [ ] GitHub Actions workflow runs green on ubuntu
- [ ] No clippy warnings, no fmt violations
