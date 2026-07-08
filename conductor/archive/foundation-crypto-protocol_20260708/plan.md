# Implementation Plan: Foundation: Crypto Primitives & Wire Protocol

## Phase 1: Crypto Primitives

### Task: X25519 Key Exchange
- [x] Create `crates/core/src/crypto/keypair.rs`
- [x] Implement `KeyPair` struct with `generate()` method
- [x] Implement `shared_secret()` using X25519 ECDH
- [x] Add zeroize support for key material
- [x] Write unit tests for key generation
- [x] Write unit tests for shared secret computation
- [x] Verify both parties compute same shared secret

### Task: HKDF-SHA256 Key Derivation
- [x] Create `crates/core/src/crypto/kdf.rs`
- [x] Implement `derive_session_keys()` function
- [x] Derive two keys: `enc_d2s` and `enc_s2d`
- [x] Use context strings: `"openmirror-v1-d2s-enc"` and `"openmirror-v1-s2d-enc"`
- [x] Write unit tests for key derivation
- [x] Verify deterministic output for same inputs

### Task: ChaCha20-Poly1305 AEAD
- [x] Create `crates/core/src/crypto/aead.rs`
- [x] Implement `encrypt()` function with nonce and AAD
- [x] Implement `decrypt()` function with nonce and AAD
- [x] Construct nonce from sequence number (12 bytes)
- [x] Construct AAD from frame_type || seq_number || timestamp
- [x] Write unit tests for encrypt/decrypt roundtrip
- [x] Add property-based tests using proptest
- [x] Verify authentication tag rejects tampered ciphertext

### Task: Key Fingerprint
- [x] Create `crates/core/src/crypto/fingerprint.rs`
- [x] Implement SHA256 of concatenated public keys
- [x] Convert hash to BIP39 6-word phrase
- [x] Write unit tests for fingerprint generation
- [x] Verify same inputs produce same fingerprint

### Task: Replay Protection
- [x] Create `crates/core/src/crypto/replay_protection.rs`
- [x] Implement `ReplayProtection` struct
- [x] Track last seen sequence number per session
- [x] Reject duplicate sequence numbers
- [x] Reject out-of-order sequence numbers
- [x] Write unit tests for replay detection

## Phase 2: Wire Protocol

### Task: Frame Types
- [x] Create `crates/core/src/protocol/frame.rs`
- [x] Define `FrameType` enum: VideoFrame, ControlEvent, Heartbeat, Error, Handshake
- [x] Implement `Frame` struct with header and payload
- [x] Make all types serializable with bincode
- [x] Write unit tests for frame serialization

### Task: Handshake Protocol
- [x] Create `crates/core/src/protocol/handshake.rs`
- [x] Define `HelloDesktop` struct: version, pubkey, caps
- [x] Define `HelloDevice` struct: version, pubkey, device_info, caps
- [x] Implement handshake flow: desktop sends HelloDesktop, device responds with HelloDevice
- [x] Both parties derive session keys from shared secret
- [x] Write unit tests for handshake completion

### Task: Control Events
- [x] Create `crates/core/src/protocol/control.rs`
- [x] Define `ControlEvent` enum: Touch, Key, Scroll, Text, Rotate
- [x] Implement coordinate mapping for touch events
- [x] Implement key code mapping for keyboard events
- [x] Write unit tests for event serialization

### Task: Frame Codec
- [x] Create `crates/core/src/protocol/frame_codec.rs`
- [x] Implement length-prefixed framing encoder
- [x] Implement length-prefixed framing decoder
- [x] Handle partial reads/writes
- [x] Write unit tests for encode/decode roundtrip
- [x] Write unit tests for partial frame handling

## Phase 3: Integration & Documentation

### Task: Module Integration
- [x] Create `crates/core/src/crypto/mod.rs`
- [x] Create `crates/core/src/protocol/mod.rs`
- [x] Re-export public API from `crates/core/src/lib.rs`
- [x] Ensure all modules compile together

### Task: Protocol Documentation
- [x] Update `docs/TRD` with frame format specification
- [x] Document nonce construction
- [x] Document AAD format
- [x] Document key derivation context strings

### Task: Test Coverage
- [x] Run coverage report on crypto module
- [x] Run coverage report on protocol module
- [x] Achieve 95% coverage target
- [x] Document any uncovered edge cases

## Verification Checklist
- [x] All unit tests pass
- [x] All property-based tests pass
- [x] No `unwrap()` in production code
- [x] No custom crypto implementations
- [x] All key material uses zeroize
- [x] Documentation updated
- [x] Code review completed

## Phase: Review Fixes
- [x] Task: Apply review suggestions
