package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class CapabilityNegotiationTest {

    @Test
    fun intersectionIsLimitedToMutuallySupportedKnownBits() {
        val local = CapabilityNegotiation(
            PROTOCOL_VERSION,
            CAPABILITY_VIDEO or CAPABILITY_AUDIO or CAPABILITY_FILE_TRANSFER,
            "Android",
        )
        val remote = CapabilityNegotiation(
            PROTOCOL_VERSION,
            CAPABILITY_VIDEO or CAPABILITY_FILE_TRANSFER or CAPABILITY_CLIPBOARD,
            "Desktop",
        )
        assertEquals(
            CAPABILITY_VIDEO or CAPABILITY_FILE_TRANSFER,
            negotiateCapabilities(local, remote),
        )
    }

    @Test
    fun invalidMessageFailsClosed() {
        val valid = CapabilityNegotiation(PROTOCOL_VERSION, CAPABILITY_VIDEO, "Android")
        assertNull(negotiateCapabilities(valid, valid.copy(protocolVersion = 0)))
        assertNull(negotiateCapabilities(valid, valid.copy(protocolVersion = 3)))
        assertNull(negotiateCapabilities(valid, valid.copy(capabilities = 1 shl 12)))
        assertNull(negotiateCapabilities(valid, valid.copy(displayName = "")))
        assertNull(negotiateCapabilities(valid, valid.copy(displayName = "   ")))
        assertNull(negotiateCapabilities(valid, valid.copy(displayName = "a\nb")))
        assertNull(negotiateCapabilities(valid, valid.copy(displayName = "x".repeat(65))))
        assertNull(
            negotiateCapabilities(valid.copy(protocolVersion = 0), valid)
        )
    }

    @Test
    fun androidCapabilitiesGateAudioOnApi29() {
        val pre29 = androidCapabilities(28)
        assertEquals(0, pre29 and CAPABILITY_AUDIO)
        assertEquals(CAPABILITY_VIDEO, pre29 and CAPABILITY_VIDEO)
        assertEquals(CAPABILITY_CONTROL, pre29 and CAPABILITY_CONTROL)
        assertEquals(CAPABILITY_FILE_TRANSFER, pre29 and CAPABILITY_FILE_TRANSFER)

        val api29 = androidCapabilities(29)
        assertEquals(CAPABILITY_AUDIO, api29 and CAPABILITY_AUDIO)
        assertEquals(CAPABILITY_CONTROL, api29 and CAPABILITY_CONTROL)
        assertEquals(KNOWN_CAPABILITIES, api29)
    }

    @Test
    fun androidCapabilitiesOmitVideoWhenProbeFindsNoEncoder() {
        val noVideo = androidCapabilities(33, videoSupported = false)
        assertEquals(0, noVideo and CAPABILITY_VIDEO)
        assertEquals(CAPABILITY_CONTROL, noVideo and CAPABILITY_CONTROL)
        assertEquals(
            0,
            androidCapabilityNegotiation("Android", 33, videoSupported = false)!!.capabilities and CAPABILITY_VIDEO,
        )
    }

    @Test
    fun androidAdvertisedNegotiationIsValid() {
        val local = androidCapabilityNegotiation("Android", 33)
        assertNotNull(local)
        assertEquals(CAPABILITY_VIDEO, local!!.capabilities and CAPABILITY_VIDEO)
        assertNull(androidCapabilityNegotiation("", 33))
    }

    @Test
    fun androidAdvertisedNegotiationMasksByDevicePermissions() {
        val defaults = androidCapabilityNegotiation(
            "Android",
            33,
            DesktopTrust.DEFAULT_PERMISSIONS,
        )!!
        assertEquals(CAPABILITY_VIDEO or CAPABILITY_CONTROL, defaults.capabilities)
        val all = androidCapabilityNegotiation("Android", 33, KNOWN_CAPABILITIES)!!
        assertEquals(KNOWN_CAPABILITIES, all.capabilities)
        val noScreen = androidCapabilityNegotiation("Android", 33, CAPABILITY_CONTROL)!!
        assertEquals(CAPABILITY_CONTROL, noScreen.capabilities)
    }
}
