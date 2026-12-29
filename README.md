# OpenMirror

Open-source, end-to-end encrypted screen mirroring and control between a desktop and an Android phone. One minimal window that is just your phone screen.

- **Desktop (Host):** pure Rust UI (`eframe`/`egui` + `wgpu`)
- **Android (Companion):** Kotlin, `MediaProjection` + Accessibility
- **Transport:** Wi-Fi (primary) or USB (AOA primary, ADB fallback), one E2E-encrypted framed stream
- **Pairing:** QR over LAN or USB plug-in, 6-digit SAS confirmation, auto-reconnect without an account
- **License:** Apache-2.0, no cloud, no telemetry, no paid tier

## Status

Early v1 scaffold after the minimal reset. The repository contains the crypto and framing core, the desktop shell, and the Android companion skeleton. iOS is deferred.

## Structure

```
crates/core      E2E crypto primitives + v1 wire framing
crates/desktop   Pure Rust Host window
android          Kotlin Companion app skeleton
docs/adr         Architecture decisions
GLOSSARY.md      Domain vocabulary
```

## Build and test

```bash
cargo test -p openmirror-core
cargo check -p openmirror-desktop
```

## Decisions

See `docs/adr/` and `GLOSSARY.md`. Product surface is locked in `docs/adr/0004-v1-scope-minimal-mirror.md`.
