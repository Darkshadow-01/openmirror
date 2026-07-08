# Changelog

## 0.1.0 (unreleased)

- Initial monorepo scaffold
- Rust workspace with core, cli, relay crates (desktop deferred to Phase 2)
- CI/CD pipelines (build, test, release)
- Crypto: X25519 keypair + ECDH, HKDF-SHA256 KDF, ChaCha20-Poly1305 AEAD
- Wire protocol: frame types, handshake, control events, bincode codec
- Key fingerprint (SHA-256) + BIP39 SAS phrase
- Replay protection (monotonic sequence counter)
- Property-based tests (proptest) for AEAD correctness
- 36 tests, 0 warnings, clean clippy
- CLI binary scaffold with flat clap argument parser
- Android server and companion APK stubs
- iOS companion app and broadcast extension stubs
- Relay server binary stub
- Documentation: README, PROTOCOL, CONTRIBUTING, SECURITY, LICENSE
