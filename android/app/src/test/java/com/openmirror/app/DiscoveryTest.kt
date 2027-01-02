package com.openmirror.app

import com.openmirror.protocol.Endpoint
import com.openmirror.protocol.KeyPair
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class DiscoveryTest {
    @Test
    fun parsesBase64UrlHostIdentityAndRejectsInvalidTxt() {
        val identity = KeyPair.generate().public
        val encoded = Base64.getUrlEncoder().withoutPadding().encodeToString(identity.bytes)
        assertEquals(identity, parseDiscoveryIdentity(encoded))
        assertNull(parseDiscoveryIdentity(null))
        assertNull(parseDiscoveryIdentity(""))
        assertNull(parseDiscoveryIdentity("not-base64!"))
        assertNull(parseDiscoveryIdentity("AAAA"))
    }

    @Test
    fun serviceLostClearsSeenSoRediscoveryIsEmittedAgain() {
        val seen = DiscoverySeen()
        val endpoint = Endpoint("192.168.1.20", 47654)
        assertTrue(seen.resolved("OpenMirror-a", endpoint))
        assertFalse(seen.resolved("OpenMirror-a", endpoint))
        seen.lost("OpenMirror-a")
        assertTrue(seen.resolved("OpenMirror-a", endpoint))
    }

    @Test
    fun serviceLostForOneNameKeepsEndpointSeenWhileAnotherNameUsesIt() {
        val seen = DiscoverySeen()
        val endpoint = Endpoint("192.168.1.20", 47654)
        assertTrue(seen.resolved("OpenMirror-a", endpoint))
        assertFalse(seen.resolved("OpenMirror-b", endpoint))
        seen.lost("OpenMirror-a")
        assertFalse(seen.resolved("OpenMirror-c", endpoint))
        seen.lost("OpenMirror-b")
        seen.lost("OpenMirror-c")
        assertTrue(seen.resolved("OpenMirror-d", endpoint))
    }
}
