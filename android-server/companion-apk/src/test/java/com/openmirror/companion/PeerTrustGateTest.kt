package com.openmirror.companion

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * P1b (council security F1, WiFi/QUIC path): device-side trusted-peer
 * enforcement.
 *
 * Negative handshake tests on the pure authorization decision — control
 * dispatch must be refused for any peer whose X25519 public key does not match
 * the persisted TOFU pin, and refused for everyone while no pin exists
 * (fail closed, no silent auto-trust).
 */
class PeerTrustGateTest {

    private fun key32(fill: Int): ByteArray = ByteArray(32) { fill.toByte() }

    // --- fail closed: no pin ---------------------------------------------

    @Test
    fun refusesControlWhenNoPinExists() {
        assertFalse(MirrorQuicServer.pinMatches(null, key32(1)))
    }

    @Test
    fun refusesControlWhenPinEmpty() {
        assertFalse(MirrorQuicServer.pinMatches(ByteArray(0), key32(1)))
    }

    @Test
    fun refusesControlWhenPeerKeyMissing() {
        assertFalse(MirrorQuicServer.pinMatches(key32(1), null))
    }

    @Test
    fun refusesControlWhenPeerKeyEmpty() {
        assertFalse(MirrorQuicServer.pinMatches(key32(1), ByteArray(0)))
    }

    // --- core F1 negative: mismatched peer never authorized ---------------

    @Test
    fun refusesControlForDifferentPeerAfterPin() {
        // user confirmed desktop A; desktop B completes the same handshake
        assertFalse(MirrorQuicServer.pinMatches(key32(1), key32(2)))
    }

    @Test
    fun refusesControlForMalformedPeerKey() {
        assertFalse(MirrorQuicServer.pinMatches(key32(1), ByteArray(31) { 9 }))
        assertFalse(MirrorQuicServer.pinMatches(key32(1), ByteArray(33) { 9 }))
        assertFalse(MirrorQuicServer.pinMatches(ByteArray(31) { 9 }, key32(1)))
    }

    @Test
    fun refusesControlForNullOnBothSides() {
        assertFalse(MirrorQuicServer.pinMatches(null, null))
    }

    // --- positive control -------------------------------------------------

    @Test
    fun authorizesPinnedPeer() {
        assertTrue(MirrorQuicServer.pinMatches(key32(1), key32(1)))
    }

    @Test
    fun pinSurvivesRepinSemantics() {
        // after re-pinning to B (trustDesktop overwrite), old A no longer matches
        val store = key32(2)          // prefs now hold B
        assertFalse(MirrorQuicServer.pinMatches(store, key32(1)))
        assertTrue(MirrorQuicServer.pinMatches(store, key32(2)))
    }
}
