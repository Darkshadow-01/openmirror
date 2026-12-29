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

/** #92: per-device feature switches persist and default sensitive features off. */
class DesktopTrustPermissionsTest {

    private class FakePermissionsStore : DesktopTrust.TrustStore {
        private var pinned: ByteArray? = null
        private var mask: Int = DesktopTrust.DEFAULT_PERMISSIONS
        override fun getTrustedPubKey(): ByteArray? = pinned
        override fun trust(pubKey: ByteArray) { pinned = pubKey.copyOf() }
        override fun forget() { pinned = null }
        override fun getPermissionsMask(): Int = mask
        override fun setPermissionsMask(mask: Int) { this.mask = mask }
    }

    private fun key32(fill: Int): ByteArray = ByteArray(32) { fill.toByte() }

    @Test
    fun defaultsLeaveSensitiveFeaturesOff() {
        val trust = DesktopTrust(FakePermissionsStore())
        trust.trust(key32(1))
        assertTrue(trust.allows(key32(1), CAPABILITY_VIDEO))
        assertTrue(trust.allows(key32(1), CAPABILITY_CONTROL))
        assertFalse(trust.allows(key32(1), CAPABILITY_CLIPBOARD))
        assertFalse(trust.allows(key32(1), CAPABILITY_NOTIFICATIONS))
        assertFalse(trust.allows(key32(1), CAPABILITY_FILE_TRANSFER))
        assertFalse(trust.allows(key32(1), CAPABILITY_AUDIO))
        assertFalse(trust.allows(key32(2), CAPABILITY_CONTROL))
    }

    @Test
    fun switchesPersistAndResetOnForgetOrReplacement() {
        val store = FakePermissionsStore()
        val trust = DesktopTrust(store)
        trust.trust(key32(1))
        trust.setPermissions(KNOWN_CAPABILITIES)
        assertTrue(DesktopTrust(store).allows(key32(1), CAPABILITY_CLIPBOARD))
        assertTrue(DesktopTrust(store).allows(key32(1), CAPABILITY_AUDIO))

        trust.forget()
        assertFalse(trust.allows(key32(1), CAPABILITY_CLIPBOARD))
        trust.trust(key32(1))
        assertFalse("forget resets switches to safe defaults", trust.allows(key32(1), CAPABILITY_CLIPBOARD))

        trust.setPermissions(KNOWN_CAPABILITIES)
        trust.trust(key32(2))
        assertFalse("replacing the pinned desktop resets switches", trust.allows(key32(2), CAPABILITY_CLIPBOARD))
        assertTrue(trust.allows(key32(2), CAPABILITY_VIDEO))
        assertTrue(trust.allows(key32(2), CAPABILITY_CONTROL))
    }

    @Test
    fun unknownCapabilityBitsFailClosed() {
        val store = FakePermissionsStore()
        val trust = DesktopTrust(store)
        trust.trust(key32(1))
        var threw = false
        try {
            trust.setPermissions(KNOWN_CAPABILITIES or (1 shl 12))
        } catch (_: IllegalArgumentException) {
            threw = true
        }
        assertTrue(threw)
        store.setPermissionsMask(KNOWN_CAPABILITIES or (1 shl 12))
        assertTrue(trust.allows(key32(1), CAPABILITY_VIDEO))
        assertFalse(trust.allows(key32(1), CAPABILITY_CLIPBOARD))
    }
}
