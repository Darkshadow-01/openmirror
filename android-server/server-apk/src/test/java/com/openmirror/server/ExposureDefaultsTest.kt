package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * P0-2a: no reachable non-loopback listener or mDNS advertisement exists
 * unless the caller explicitly opts into LAN exposure.
 */
class ExposureDefaultsTest {

    @Test
    fun lanExposureRequiresExplicitOptIn() {
        assertFalse(lanExposureEnabled(enableLan = false, pairingUri = null))
        assertFalse(lanExposureEnabled(enableLan = false, pairingUri = ""))
        assertFalse(lanExposureEnabled(enableLan = false, pairingUri = "   "))
        assertTrue(lanExposureEnabled(enableLan = true, pairingUri = null))
        assertTrue(
            lanExposureEnabled(
                enableLan = false,
                pairingUri = "openmirror://pair?v=1&host=192.168.1.20&port=7200",
            )
        )
    }

    @Test
    fun serviceAndActivityGateLanExposure() {
        val socket = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        val activity = serverApkSource("src/main/java/com/openmirror/server/PermissionActivity.kt")

        assertTrue(socket.contains("ServerSocket(port, 1, InetAddress.getLoopbackAddress())"))
        assertFalse(socket.contains("ServerSocket(port, 1)"))
        assertTrue(mirror.contains("const val EXTRA_ENABLE_LAN = \"enable_lan\""))
        assertTrue(mirror.contains("val lanEnabled = lanExposureEnabled("))
        assertTrue(mirror.contains("if (lanEnabled && Build.VERSION.SDK_INT >= 26)"))
        assertTrue(activity.contains("EXTRA_ENABLE_LAN"))

        val gate = mirror.indexOf("val lanEnabled = lanExposureEnabled(")
        val listener = mirror.indexOf("QuicLanServer(")
        val mdns = mirror.indexOf("MdnsAdvertiser(")
        assertTrue("LAN listener must sit inside the opt-in gate", gate >= 0 && gate < listener)
        assertTrue("mDNS must sit inside the opt-in gate", gate in 0 until mdns && listener < mdns)
    }
}
