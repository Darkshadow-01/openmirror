package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class LanDiscoveryTest {

    private val fingerprint = "0123456789abcdef"

    @Test
    fun txtRecordsUseDocumentedKeysAndShortCapabilityNames() {
        val records = lanTxtRecords(
            LanAdvertisement(
                fingerprintHex = fingerprint,
                capabilities = CAPABILITY_VIDEO or CAPABILITY_AUDIO or CAPABILITY_CLIPBOARD or
                    CAPABILITY_NOTIFICATIONS or CAPABILITY_FILE_TRANSFER,
            )
        )
        assertNotNull(records)
        val txt = records!!
        assertEquals("2", txt["v"])
        assertEquals("android", txt["plat"])
        assertEquals(fingerprint, txt["fp"])
        assertEquals("video,audio,clip,notif,file", txt["caps"])
        assertEquals(4, txt.size)
    }

    @Test
    fun txtRoundTripsThroughParser() {
        val ad = LanAdvertisement(fingerprint, CAPABILITY_VIDEO or CAPABILITY_CONTROL, "android")
        val parsed = parseLanTxt(lanTxtRecords(ad)!!)
        assertEquals(ad, parsed)
    }

    @Test
    fun parserAcceptsLegacyVersionOneButRejectsUnknownVersion() {
        val base = lanTxtRecords(LanAdvertisement(fingerprint, CAPABILITY_VIDEO))!!
        assertNotNull(parseLanTxt(base + ("v" to "1")))
        assertNull(parseLanTxt(base + ("v" to "3")))
        assertNull(parseLanTxt(base + ("v" to "x")))
        assertNull(parseLanTxt(base - "v"))
    }

    @Test
    fun parserRejectsInvalidTxtValuesFailClosed() {
        val base = lanTxtRecords(LanAdvertisement(fingerprint, CAPABILITY_VIDEO))!!
        assertNull(parseLanTxt(base + ("plat" to "windows")))
        assertNull(parseLanTxt(base - "plat"))
        assertNull(parseLanTxt(base + ("fp" to "nothex")))
        assertNull(parseLanTxt(base + ("fp" to "0123456789abcde")))
        assertNull(parseLanTxt(base + ("caps" to "video,teleport")))
        assertNull(parseLanTxt(base - "caps"))
        assertNull(parseLanTxt(base + ("caps" to "video,")))
    }

    @Test
    fun parserNormalizesUppercaseFingerprint() {
        val base = lanTxtRecords(LanAdvertisement(fingerprint, CAPABILITY_VIDEO))!!
        val parsed = parseLanTxt(base + ("fp" to "0123456789ABCDEF"))
        assertEquals(fingerprint, parsed?.fingerprintHex)
    }

    @Test
    fun advertisementRejectsInvalidCapabilitiesAndPlatform() {
        assertNull(lanTxtRecords(LanAdvertisement(fingerprint, 1 shl 20)))
        assertNull(lanTxtRecords(LanAdvertisement("bad", CAPABILITY_VIDEO)))
        assertNull(lanTxtRecords(LanAdvertisement(fingerprint, CAPABILITY_VIDEO, "windows")))
        assertNull(lanTxtRecords(LanAdvertisement(fingerprint, CAPABILITY_VIDEO, port = 0)))
    }

    @Test
    fun discoveryFingerprintIsStableTruncatedSha256Hex() {
        val fp = discoveryFingerprint("device-seed".toByteArray())
        assertEquals(DISCOVERY_FINGERPRINT_HEX_LEN, fp.length)
        assertFalse(fp.any { it !in '0'..'9' && it !in 'a'..'f' })
        assertEquals(fp, discoveryFingerprint("device-seed".toByteArray()))
        assertFalse(fp == discoveryFingerprint("other-seed".toByteArray()))
    }
}
