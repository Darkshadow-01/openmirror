package com.openmirror.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AdbLaunchTest {
    @Test
    fun parsesPortAndOptionalPairingPayloadFromIntentExtras() {
        val payload = """{"version":1,"address":"192.168.1.20"}"""
        assertEquals(
            AdbLaunch.Request(47654, payload),
            AdbLaunch.parse("47654", payload),
        )
        assertEquals(
            AdbLaunch.Request(47654, null),
            AdbLaunch.parse("47654", null),
        )
        assertEquals(
            AdbLaunch.Request(47654, null),
            AdbLaunch.parse("47654", ""),
        )
    }

    @Test
    fun rejectsMissingInvalidOrOutOfRangePort() {
        assertNull(AdbLaunch.parse(null, "{}"))
        assertNull(AdbLaunch.parse("", "{}"))
        assertNull(AdbLaunch.parse("not-a-port", "{}"))
        assertNull(AdbLaunch.parse("0", "{}"))
        assertNull(AdbLaunch.parse("65536", "{}"))
    }
}
