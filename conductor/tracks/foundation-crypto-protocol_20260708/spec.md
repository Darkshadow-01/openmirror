# Track: Foundation: Crypto Primitives & Wire Protocol

## Overview
Establish the cryptographic foundation and wire protocol for OpenMirror. This track implements all core security primitives and the binary frame format that all future transport layers will use.

## Objectives
- Implement X25519 ECDH key exchange
- Implement ChaCha20-Poly1305 AEAD encryption
- Implement HKDF-SHA256 session key derivation
- Design and implement wire protocol frame format
- Implement replay protection via sequence numbers
- Achieve 95% unit test coverage on all crypto and protocol code

## Success Criteria
- [x] All crypto primitives pass unit tests
- [x] Property-based tests verify AEAD correctness
- [x] Wire protocol handles all frame types
- [x] Replay protection rejects duplicate/out-of-order frames
- [x] No custom crypto (all operations use `ring` crate)
- [x] Key material zeroed on drop (using `zeroize` crate)

## Out of Scope
- Transport layer (USB, QUIC, WiFi) — separate tracks
- Desktop UI integration — separate track
- Android/iOS implementation — separate tracks

## Dependencies
- `ring` crate for cryptographic operations
- `x25519-dalek` for key exchange
- `serde` + `bincode` for serialization
- `proptest` for property-based testing

## Technical Notes
- All frame types must be serializable with bincode
- Nonce construction: 12-byte monotonically increasing sequence number
- AAD: frame_type || seq_number || timestamp
- Session keys: two separate keys (D→device, device→D)
- Key fingerprint: SHA256(pubkey) → BIP39 6-word display
