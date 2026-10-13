package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * P1 (council security F1): device-side trusted-peer enforcement.
 *
 * Negative handshake tests — control dispatch must be refused for any peer
 * whose X25519 public key does not match the persisted TOFU pin, and refused
 * for everyone while no pin exists (fail closed, no silent auto-trust).
 */
class DesktopTrustTest {

    private class FakeTrustStore : DesktopTrust.TrustStore {
        private var pinned: ByteArray? = null
        override fun getTrustedPubKey(): ByteArray? = pinned
        override fun trust(pubKey: ByteArray) { pinned = pubKey.copyOf() }
        override fun forget() { pinned = null }
    }

    private fun key32(fill: Int): ByteArray = ByteArray(32) { fill.toByte() }

    // --- fail closed: no pin ---------------------------------------------

    @Test
    fun refusesControlWhenNoPinExists() {
        val trust = DesktopTrust(FakeTrustStore())
        assertFalse(trust.isTrusted(key32(1)))
    }

    @Test
    fun refusesControlWhenPeerKeyMissing() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))
        assertFalse(trust.isTrusted(null))
    }

    @Test
    fun refusesControlWhenPeerKeyEmpty() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))
        assertFalse(trust.isTrusted(ByteArray(0)))
    }

    // --- core F1 negative: mismatched peer never authorized ---------------

    @Test
    fun refusesControlForDifferentPeerAfterPin() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))       // user confirmed desktop A
        // desktop B completes the same handshake — must NOT be authorized
        assertFalse(trust.isTrusted(key32(2)))
    }

    @Test
    fun refusesControlForMalformedPeerKey() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))
        assertFalse(trust.isTrusted(ByteArray(31) { 9 }))  // wrong length
        assertFalse(trust.isTrusted(ByteArray(33) { 9 }))  // wrong length
    }

    @Test
    fun refusesControlAfterForget() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))
        assertTrue(trust.isTrusted(key32(1)))
        trust.forget()
        assertFalse(trust.isTrusted(key32(1)))
    }

    // --- positive control -------------------------------------------------

    @Test
    fun authorizesPinnedPeer() {
        val trust = DesktopTrust(FakeTrustStore())
        trust.trust(key32(1))
        assertTrue(trust.isTrusted(key32(1)))
    }

    @Test
    fun rePinReplacesOldDesktop() {
        val store = FakeTrustStore()
        val trust = DesktopTrust(store)
        trust.trust(key32(1))
        trust.trust(key32(2))        // user confirmed a new desktop
        assertFalse(trust.isTrusted(key32(1)))
        assertTrue(trust.isTrusted(key32(2)))
    }

    @Test
    fun pinPersistsAcrossTrustInstances() {
        val store = FakeTrustStore()   // shared prefs store survives restart
        DesktopTrust(store).trust(key32(7))
        assertTrue(DesktopTrust(store).isTrusted(key32(7)))
        assertFalse(DesktopTrust(store).isTrusted(key32(8)))
    }

    @Test
    fun pinnedKeyIsCopiedNotAliased() {
        val store = FakeTrustStore()
        val trust = DesktopTrust(store)
        val key = key32(1)
        trust.trust(key)
        key.fill(0)                   // caller mutates its buffer
        assertTrue(trust.isTrusted(key32(1)))
    }
}
