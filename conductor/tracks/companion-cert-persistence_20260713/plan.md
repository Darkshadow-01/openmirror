# Plan: Companion Cert Persistence

## Phase 1: Companion APK — Keystore Integration

- [ ] Task: Add Android Keystore helper class (`KeyStoreHelper.kt`)
    - [ ] Load keypair from Keystore by alias `openmirror-companion-key`
    - [ ] Generate new EC P-256 keypair and store in Keystore if not found
    - [ ] Export public key as `PublicKey` for cert generation
- [ ] Task: Modify `QuicServer.kt` to use `KeyStoreHelper`
    - [ ] Replace inline `KeyPairGenerator` with `KeyStoreHelper.loadOrGenerate()`
    - [ ] Remove ponytail comment on line 29
    - [ ] Handle API 21-22 fallback (log warning, generate ephemeral key)
- [ ] Task: Add debug delete action for development
    - [ ] Expose `KeyStoreHelper.delete()` via a debug intent or menu option

## Phase 2: Desktop — Graceful Re-Pinning

- [ ] Task: Modify `PinnedCertVerifier` in `quic.rs`
    - [ ] On pin mismatch: log warning with old/new fingerprint
    - [ ] Call `save_pinned_cert()` to update the stored fingerprint
    - [ ] Accept the connection instead of returning error
- [ ] Task: Update log messages
    - [ ] Change error-level cert mismatch to warn-level re-pin notification
    - [ ] Include both old and new fingerprint in log for audit

## Phase 3: Testing

- [ ] Task: Unit test — `KeyStoreHelper` round-trip
    - [ ] Generate keypair, store, load, verify match
- [ ] Task: Unit test — Desktop re-pinning
    - [ ] Mock `PinnedCertVerifier` with mismatched cert, verify accept + save
- [ ] Task: Integration test — reconnect after restart
    - [ ] Start companion, connect desktop, restart companion, reconnect
    - [ ] Verify no user interaction required

## Phase 4: Documentation & Cleanup

- [ ] Task: Update `openmirror-gap-analysis.md`
    - [ ] Mark companion cert persistence as complete
- [ ] Task: Update `validation-checklist.md`
    - [ ] Add WiFi reconnection test item
