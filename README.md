# OpenMirror

Open-source, end-to-end encrypted, cross-platform screen mirroring and control.

**Android USB & WiFi** · **iOS read-only** · **CLI automation**

---

## Status

Phase 1 complete: crypto primitives (X25519, ChaCha20-Poly1305, HKDF-SHA256)
and wire protocol implemented in Rust. 36 tests, 0 warnings.
See [docs/Implementation_Plan](./docs/Implementation_Plan) for roadmap.

## License

- Core crates (`crates/core`, `crates/cli`): **Apache 2.0**
- Relay server (`crates/relay`): **AGPL-3.0**

## Repository Map

| Path | Purpose |
|------|---------|
| `crates/core` | Shared Rust library: crypto (X25519, HKDF, AEAD) + wire protocol |
| `crates/cli` | Headless CLI stub for automation |
| `crates/relay` | Optional relay server stub (AGPL) |
| `crates/desktop` | Tauri desktop app — deferred to Phase 2 |
| `android-server/` | Kotlin Gradle project (server APK + companion APK) |
| `ios-app/` | Swift Xcode project (companion app + broadcast extension) |
| `docs/` | Architecture, protocol, and deployment documentation |

## Quick Start

```bash
# Build all Rust crates
cargo build --workspace

# Run tests
cargo test -p openmirror-core
```

## Architecture

See [PROTOCOL.md](./PROTOCOL.md) for wire protocol specification.
