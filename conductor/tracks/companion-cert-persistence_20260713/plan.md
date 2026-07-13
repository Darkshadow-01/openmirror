# Plan: Companion Cert Persistence

## Phase 1: Companion APK — Keystore Integration

- [x] Task: Add Android Keystore helper class (`KeyStoreHelper.kt`)
    - [x] Load keypair from Keystore by alias `openmirror-companion-key`
    - [x] Generate new EC P-256 keypair and store in Keystore if not found
    - [x] Export public key as `PublicKey` for cert generation
- [x] Task: Modify `QuicServer.kt` to use `KeyStoreHelper`
    - [x] Replace inline `KeyPairGenerator` with `KeyStoreHelper.loadOrGenerate()`
    - [x] Remove ponytail comment on line 29
    - [x] Handle API 21-22 fallback (log warning, generate ephemeral key)
- [x] Task: Add debug delete action for development
    - [x] Expose `KeyStoreHelper.delete()` via a debug intent or menu option

## Phase 2: Desktop — Graceful Re-Pinning

- [x] Task: Modify `PinnedCertVerifier` in `quic.rs`
    - [x] On pin mismatch: log warning with old/new fingerprint
    - [x] Call `save_pinned_cert()` to update the stored fingerprint
    - [x] Accept the connection instead of returning error
- [x] Task: Update log messages
    - [x] Change error-level cert mismatch to warn-level re-pin notification
    - [x] Include both old and new fingerprint in log for audit

## Phase 3: Testing

- [ ] Task: Unit test — `KeyStoreHelper` round-trip
    - [ ] Generate keypair, store, load, verify match
- [x] Task: Unit test — Desktop re-pinning
    - [x] Mock `PinnedCertVerifier` with mismatched cert, verify accept + save
- [ ] Task: Integration test — reconnect after restart
    - [ ] Start companion, connect desktop, restart companion, reconnect
    - [ ] Verify no user interaction required

## Phase 4: Documentation & Cleanup

- [x] Task: Update `openmirror-gap-analysis.md`
    - [x] Mark companion cert persistence as complete
- [x] Task: Update `validation-checklist.md`
    - [x] Add WiFi reconnection test items

## Phase: Review Fixes

- [x] Task: Apply review suggestions d47f4d0
