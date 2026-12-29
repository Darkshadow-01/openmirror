package com.openmirror.server

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The capability registry (`protocol/v0/capabilities.json`) is the single
 * machine-readable source; `CapabilitiesGenerated.kt` is generated from it and
 * copied here as a test resource. This test fails naming the capability whose
 * Kotlin constant drifted, and pins the discovery TXT names to the same source.
 */
class CapabilityRegistryTest {

    private val registry: JSONObject by lazy {
        val stream = javaClass.classLoader!!.getResourceAsStream("capabilities.json")
            ?: throw RuntimeException("capabilities.json not found")
        JSONObject(String(stream.readBytes()))
    }

    @Test
    fun kotlinConstantsMatchCapabilityRegistry() {
        assertEquals(
            "protocol version drifted from registry",
            registry.getInt("protocol_version"),
            PROTOCOL_VERSION,
        )
        assertEquals(
            "minimum supported protocol version drifted from registry",
            registry.getInt("min_supported_protocol_version"),
            MIN_SUPPORTED_PROTOCOL_VERSION,
        )

        val constants = mapOf(
            "CAPABILITY_VIDEO" to CAPABILITY_VIDEO,
            "CAPABILITY_AUDIO" to CAPABILITY_AUDIO,
            "CAPABILITY_CONTROL" to CAPABILITY_CONTROL,
            "CAPABILITY_CLIPBOARD" to CAPABILITY_CLIPBOARD,
            "CAPABILITY_NOTIFICATIONS" to CAPABILITY_NOTIFICATIONS,
            "CAPABILITY_FILE_TRANSFER" to CAPABILITY_FILE_TRANSFER,
        )
        val caps = registry.getJSONArray("capabilities")
        assertEquals(
            "registry capability count drifted from CapabilityRegistryTest coverage",
            constants.size,
            caps.length(),
        )
        var expectedKnown = 0
        val txtPairs = mutableListOf<Pair<String, Int>>()
        for (i in 0 until caps.length()) {
            val cap = caps.getJSONObject(i)
            val name = cap.getString("const")
            val mask = cap.getInt("mask")
            val bit = cap.getInt("bit")
            assertEquals("$name mask must equal 1 shl bit", 1 shl bit, mask)
            assertEquals(
                "Kotlin constant $name drifted from protocol/v0/capabilities.json",
                mask,
                constants[name],
            )
            expectedKnown = expectedKnown or mask
            txtPairs += cap.getString("txt") to mask
        }
        assertEquals(
            "KNOWN_CAPABILITIES drifted from registry",
            registry.getInt("known_capabilities_mask"),
            expectedKnown,
        )
        assertEquals("KNOWN_CAPABILITIES drifted from registry", expectedKnown, KNOWN_CAPABILITIES)

        // Discovery `caps` TXT names come from the same registry.
        assertEquals(
            "discovery TXT names drifted from the capability registry",
            txtPairs.joinToString(",") { it.first },
            capabilityTxt(expectedKnown),
        )
        assertEquals(
            "discovery TXT parse must round-trip registry names",
            expectedKnown,
            parseCapabilityTxt(txtPairs.joinToString(",") { it.first }),
        )
    }
}
