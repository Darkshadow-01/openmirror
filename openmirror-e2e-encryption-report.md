# OpenMirror E2E Encryption Code Audit Report

**Date**: 2026-07-12  
**Scope**: All crypto and transport code paths  
**Auditor**: Antigravity automated code inspection  
**Verdict per component**: `IMPLEMENTED` | `PARTIAL` | `STUB` | `MISSING` | `NOT-WIRED`

---

## Executive Summary

The core Rust cryptographic library (`crates/core/src/crypto/`) is **well-implemented**, standards-compliant, and property-tested. The encrypted video transport over USB (`encrypted_video.rs`) is **functionally complete** end-to-end. The QUIC/WiFi transport path **lacks application-layer E2E encryption** — it delegates to QUIC/TLS but does not layer the X25519+HKDF session keys on top. The Android server-side crypto mirrors the Rust implementation correctly. The iOS encryption handshake is **NOT-WIRED** (EncryptionHandshake.swift exists but is not called from QUICServer.swift). The replay protection implementation has a design gap on the control path.

---

## 1. Key Exchange (X25519 ECDH)

**Status**: `IMPLEMENTED` (Rust + Android), `NOT-WIRED` (iOS)

### Rust (`crates/core/src/crypto/kex.rs`)
- Uses `x25519-dalek` crate for X25519 ECDH.
- `compute_shared_secret(our_private, their_public)` → 32-byte `SharedSecret`.
- `SharedSecret` implements `Drop` + calls `zeroize()` — secure erasure ✅
- No custom crypto; delegates to `x25519-dalek` ✅

### Android (`SocketServer.kt`)
- `KeyPairGenerator.getInstance("X25519")` + `KeyAgreement.getInstance("X25519")` via Android JCA.
- Hand-coded DER wrapping (`x25519RawToX509Der`) for JCA interoperability — correct per RFC 8410 (OID 1.3.101.110).
- Requires `Build.VERSION.SDK_INT >= 28` (Android 9+). Falls back with `return false` on older devices.

### iOS (`EncryptionHandshake.swift`)
- Uses `CryptoKit.Curve25519.KeyAgreement` — correct API.
- **NOT WIRED**: `QUICServer.processReceivedData()` only prints "Received N bytes". No handshake call. iOS WiFi is effectively unencrypted at the application layer.

---

## 2. Session Key Derivation (HKDF-SHA256)

**Status**: `IMPLEMENTED` (Rust + Android), `DIVERGENT` (iOS)

### Rust (`crates/core/src/crypto/kdf.rs`)
```
salt   = "openmirror-v1"
d2s    = HKDF-SHA256(shared_secret, salt, info="openmirror-v1-d2s-enc")[0:32]
s2d    = HKDF-SHA256(shared_secret, salt, info="openmirror-v1-s2d-enc")[0:32]
```
- Two directional keys derived, each 32 bytes. Keys zeroized on drop.

### Android (`SocketServer.kt → hkdfSha256`)
- Hand-rolled HKDF with `HmacSHA256`. Extract + expand steps correct.
- Labels match Rust exactly: `"openmirror-v1-d2s-enc"` and `"openmirror-v1-s2d-enc"`.
- Assignment: `sessionKey = s2d` (video), `controlKey = d2s` (control) — matches Rust convention ✅

### iOS (`EncryptionHandshake.swift`)
```swift
return sharedSecret.hkdfDerivedSymmetricKey(
    using: SHA256.self,
    salt: Data(),          // EMPTY SALT — incompatible with "openmirror-v1"
    sharedInfo: Data(),    // EMPTY INFO — no directional separation
    outputByteCount: 32
)
```
- **BUG**: Empty salt and info diverge from Rust/Android. Single key derived instead of two.
- Not currently active (handshake not wired), so no live interop failure yet.

---

## 3. AEAD Encryption (ChaCha20-Poly1305)

**Status**: `IMPLEMENTED` (Rust), `IMPLEMENTED` (Android video), `PARTIAL` (Android control), `NOT-WIRED` (iOS)

### Rust (`crates/core/src/crypto/aead.rs`)
- `ring::aead::CHACHA20_POLY1305`.
- Nonce: `[seq:u64 BE][stream_id:u32 BE]` = 12 bytes.
- AAD: `"openmirror-video"` (VIDEO_STREAM_ID=1), `"openmirror-control"` (CONTROL_STREAM_ID=2).
- Tag is separated from ciphertext in wire format.

### Android Video Encryption (`SocketServer.kt → encryptIfNeeded`)
- `Cipher.getInstance("ChaCha20-Poly1305")` ✅
- Nonce: `ByteBuffer(12).putLong(seq).putInt(1)` ✅  
- AAD: `"openmirror-video"` ✅
- **Plaintext fallback**: `sessionKey ?: return nalData` — unencrypted if key null.

### Android Control Decryption (`SocketServer.kt → handleControlFrame`)
- Decryption path correct. AAD: `"openmirror-control"` ✅
- **Missing**: No sequence number monotonicity check before decryption. Replayed control events (e.g., a captured `input tap`) will pass AEAD decryption and be dispatched.

### iOS
- `EncryptionHandshake.swift` has `encrypt()/decrypt()` using `ChaChaPoly.seal/open` ✅
- Not integrated into any active send path.

---

## 4. SAS Fingerprint (Pairing Verification)

**Status**: `IMPLEMENTED` (Rust core + Desktop display), `UI-ONLY` (iOS display)

### Rust (`fingerprint.rs`)
- `compute_combined_fingerprint(pk_a, pk_b)` sorts keys lexicographically before SHA-256.
- Order-independent: both peers compute the same fingerprint ✅
- `fingerprint_to_sas_string()` = first 12 hex chars (48-bit SAS).
  - **Note**: Hex is harder to compare than BIP39 words. Documented as tech debt in code.

### Desktop
- `app.emit("session:fingerprint", &sas)` after handshake in `commands/mod.rs` ✅
- `SecurityPanel.tsx` displays in mono font with 3-char grouping ✅

### iOS (`StatusView.swift`)
- Shows `fingerprint` state but it is never populated (handshake not wired).

### Android Server
- SAS is computed during handshake in the Rust session module, not displayed on device.
- No Android-side SAS display exists.

---

## 5. Replay Protection

**Status**: `PARTIAL` — active on USB video receive, missing on control path

### Core (`crates/core/src/crypto/replay_protection.rs`)
- Monotonic check: `seq <= max_seq` → reject.
- **Gap**: `ReplayProtection` struct is defined and tested but NOT used in the active transport code paths (each transport has its own inline check).

### USB Video Path (`encrypted_video.rs → VideoReader::read_frame`)
```rust
if seq <= self.last_seq && self.last_seq != 0 {
    return Err(EncryptedVideoError("replay detected"));
}
self.last_seq = seq;
```
- Active replay protection on video stream ✅
- `last_seq != 0` exemption: seq=0 accepted at any time. Benign in practice (seq starts at 1) but should be hardened.

### Android Control Path (`SocketServer.kt → handleControlFrame`)
- **No sequence monotonicity check.** A valid captured control frame can be replayed.
- AEAD tag prevents decryption of modified or external-origin frames, but captured live frames are unprotected against replay.

---

## 6. Certificate Pinning (QUIC/WiFi)

**Status**: `IMPLEMENTED` (Desktop client), `EPHEMERAL-CERT BUG` (Android), `CRASH-BUG` (iOS)

### Desktop (`quic.rs → PinnedCertVerifier`)
- SSH-style TOFU. First connection: accept any self-signed cert, write SHA-256 fingerprint to `~/.openmirror/known_hosts`.
- Reconnect: reject on fingerprint mismatch with MITM warning.
- `verify_tls12_signature()` returns `Ok` unconditionally — cert auth is via pinning, not PKI ✅

### Android Companion
- Generates ephemeral EC cert via BouncyCastle on every `start()`.
- **Bug**: Each app restart creates a new cert, invalidating existing desktop pins. Users will see MITM error on reconnect. Not a security hole but a UX crash.

### iOS (`QUICServer.swift`)
```swift
// Line 19 — NWParameters has no mirrorProtocolOptions property
parameters.defaultProtocolStack.mirrorProtocolOptions!.createEndpoint = true

// generateSelfSignedCertificate() — SecCertificateCreateWithParameters does not exist in iOS
guard let certificate = SecCertificateCreateWithParameters(certParams as CFDictionary, &error) else {
```
- Both APIs are non-existent. **Will crash at runtime** with `EXC_BAD_INSTRUCTION`.

---

## 7. Plaintext Fallback Paths

**Status**: `PRESENT` (USB video + Android video), `N/A` (QUIC uses TLS)

### USB Video (Rust `encrypted_video.rs:91-103`)
```rust
if wire_data.len() > 16 && self.rx_key.as_bytes() != [0u8; 32] {
    // decrypt
} else {
    wire_data  // PLAINTEXT FALLBACK
}
```
- Triggers if rx_key is all-zeros OR payload ≤16 bytes.
- X25519 cannot produce an all-zero shared secret under normal conditions, but the gate should be `handshake_complete` rather than key-bytes-check.

### Android (`SocketServer.kt:413-414`)
```kotlin
val key = sessionKey ?: return nalData  // PLAINTEXT FALLBACK
```
- Triggers before handshake completes. In practice, handshake happens before first frame but the invariant is implicit.

### QUIC Path
- No application-layer AEAD. Relies on QUIC-TLS exclusively. Not a "fallback" — simply a different security model.

---

## 8. Key Storage Compliance

| Location | Private Key Storage | Verdict |
|----------|---------------------|---------|
| Desktop session keypairs | In-memory `KeyPair`, dropped per-session | ✅ COMPLIANT |
| Desktop known_hosts | SHA-256 cert fingerprints only | ✅ COMPLIANT |
| Android session keys | `@Volatile sessionKey: ByteArray?`, cleared on disconnect | ✅ COMPLIANT |
| iOS handshake key | `EncryptionHandshake.privateKey`, in-memory | ✅ COMPLIANT |

No private keys in SQLite. No private keys logged. ✅

---

## 9. Test Coverage

| Area | Rust | Android | iOS |
|------|------|---------|-----|
| Key generation | ✅ | ❌ | ❌ |
| ECDH agreement | ✅ | ❌ | ❌ |
| HKDF derivation | ✅ | ❌ | ❌ |
| AEAD round-trip | ✅ (+ proptest) | ❌ | ❌ |
| Wrong key rejection | ✅ | ❌ | ❌ |
| Replay protection | ✅ (+ proptest) | ❌ | ❌ |
| Handshake round-trip | ✅ | ❌ | ❌ |
| SAS fingerprint | ✅ | ❌ | ❌ |
| Cross-platform compat | ❌ | ❌ | ❌ |

---

## 10. Security Rule Compliance

| Rule | Status | Evidence |
|------|--------|----------|
| No plaintext transport mode | ⚠️ PARTIAL | Plaintext fallback in USB path; QUIC uses TLS only |
| No custom crypto | ✅ PASS | ring, x25519-dalek, JCA, CryptoKit |
| No private keys in SQLite | ✅ PASS | Keys in-memory only |
| No telemetry without opt-in | ✅ PASS | No analytics code found |
| Do not log secrets or session keys | ✅ PASS | Only SAS fingerprint (public) logged |

---

## Critical Findings Summary

| ID | Severity | Finding |
|----|----------|---------|
| C1 | HIGH | iOS `QUICServer.swift` uses non-existent APIs → runtime crash |
| C2 | HIGH | iOS HKDF uses empty salt/info → incompatible with Rust/Android |
| C3 | MEDIUM | Android companion ephemeral cert invalidates desktop TOFU pin on restart |
| C4 | MEDIUM | No control-event replay protection on Android server |
| C5 | MEDIUM | Plaintext fallback in USB path gated by zero-key check, not invariant |
| C6 | LOW | `last_seq != 0` exemption allows seq=0 replay in theory |
| C7 | LOW | SAS is 48-bit hex — harder to compare than BIP39 words |
| C8 | INFO | QUIC path has no application-layer AEAD (TLS only) |

---

## Verified Claims (Code-Proven)

1. ✅ USB sessions between desktop and Android are E2E encrypted: X25519 + HKDF-SHA256 + ChaCha20-Poly1305 with directional keys.
2. ✅ Session keys never stored on disk; zeroized on drop.
3. ✅ Replay protection active on USB video receive path.
4. ✅ SAS fingerprint enables out-of-band MITM detection.
5. ✅ QUIC/WiFi sessions use QUIC-TLS for transport security.
6. ✅ Certificate pinning (TOFU) implemented on desktop QUIC client.
7. ✅ iOS E2E encryption code exists but is not yet operational.
8. ✅ Android HKDF labels exactly match Rust labels (verified by inspection).
