package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Truthful control capability and lifecycle fixes: without a configured
 * loopback injector, CONTROL is never advertised or accepted; stay-awake is
 * session-scoped and restored; disconnect policy stops idle mirroring and
 * exposes an explicit Stop action.
 */
class ControlAvailabilityContractTest {

    private class FakeStore : DesktopTrust.TrustStore {
        private var pinned: ByteArray? = null
        private var mask: Int = KNOWN_CAPABILITIES
        override fun getTrustedPubKey(): ByteArray? = pinned
        override fun trust(pubKey: ByteArray) { pinned = pubKey.copyOf() }
        override fun forget() { pinned = null }
        override fun getPermissionsMask(): Int = mask
        override fun setPermissionsMask(mask: Int) { this.mask = mask }
    }

    @Test
    fun androidCapabilitiesOmitControlWhenNoInjectorIsConfigured() {
        val caps = androidCapabilities(33, controlSupported = false)
        assertEquals(0, caps and CAPABILITY_CONTROL)
        assertEquals(CAPABILITY_VIDEO, caps and CAPABILITY_VIDEO)
        val negotiation = androidCapabilityNegotiation("Android", 33, controlSupported = false)!!
        assertEquals(0, negotiation.capabilities and CAPABILITY_CONTROL)
        val defaults = androidCapabilityNegotiation(
            "Android",
            33,
            DesktopTrust.DEFAULT_PERMISSIONS,
            controlSupported = false,
        )!!
        assertEquals(CAPABILITY_VIDEO, defaults.capabilities)
    }

    @Test
    fun usbAndLanRefuseControlWhenNoInjectorIsConfigured() {
        val store = FakeStore()
        val trust = DesktopTrust(store)
        val peer = ByteArray(32) { (it + 1).toByte() }
        trust.trust(peer)

        val usb = SocketServer(trust = trust, controlSupported = false)
        set(usb, "currentPeerPubKey", peer)
        set(usb, "controlAuthorized", true)
        assertFalse(usb.inboundAllows(CAPABILITY_CONTROL))
        assertTrue(usb.inboundAllows(CAPABILITY_VIDEO))

        val lan = QuicLanServer(trust = trust, controlSupported = false)
        val connection = java.lang.reflect.Proxy.newProxyInstance(
            tech.kwik.core.QuicConnection::class.java.classLoader,
            arrayOf(tech.kwik.core.QuicConnection::class.java),
        ) { _, _, _ -> null } as tech.kwik.core.QuicConnection
        val session = lan.Session(connection).also {
            it.installKeys(peer, ByteArray(32) { (it + 33).toByte() })
            it.setCapabilities(KNOWN_CAPABILITIES)
            it.setAuthorized(true)
            it.attachWriter(LanChannel.CONTROL) { true }
            it.attachWriter(LanChannel.VIDEO) { true }
        }
        assertFalse(session.inboundAllowed(LanChannel.CONTROL))
        assertFalse(session.canSendChannel(LanChannel.CONTROL))
        assertFalse(session.send(LanChannel.CONTROL, FRAME_TYPE_CONTROL_EVENT, byteArrayOf(1)))
        assertTrue(session.inboundAllowed(LanChannel.VIDEO))
        assertTrue(session.canSendChannel(LanChannel.VIDEO))
    }

    @Test
    fun mirrorServiceWiresInjectorAvailabilityBeforeServersAndMdns() {
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        val configure = mirror.indexOf("InjectorBridge.configure(")
        val availability = mirror.indexOf("val controlSupported = InjectorBridge.isConfigured()")
        val usb = mirror.indexOf("controlSupported = controlSupported,")
        val socket = mirror.indexOf("val sock = SocketServer(")
        val lan = mirror.indexOf("val lanServer = QuicLanServer(")
        val mdns = mirror.indexOf("capabilities = androidCapabilities(")
        assertTrue(configure >= 0 && availability > configure)
        assertTrue("USB server must receive availability", usb > socket)
        assertTrue("LAN server must receive availability", mirror.indexOf("controlSupported = controlSupported,", lan) > lan)
        assertTrue("mDNS must receive availability", mirror.indexOf("controlSupported = controlSupported,", mdns) > mdns)

        val bridge = serverApkSource("src/main/java/com/openmirror/server/InjectorBridge.kt")
        assertTrue(bridge.contains("fun isConfigured(): Boolean"))
        assertTrue(bridge.contains("fun send(command: InjectionCommand): Boolean"))
        assertTrue(bridge.contains("return false"))
    }

    @Test
    fun stayAwakeOriginalStateRestoresExactlyOnSessionEnd() {
        assertEquals(0, stayOnRestoreValue("0"))
        assertEquals(7, stayOnRestoreValue("7"))
        assertEquals(3, stayOnRestoreValue("3"))
        assertEquals(null, stayOnRestoreValue("null"))
        assertEquals(null, stayOnRestoreValue("-1"))
        assertEquals(null, stayOnRestoreValue(null))

        val injector = serverApkSource("src/main/java/com/openmirror/server/InputInjector.kt")
        assertTrue(injector.contains("settings get global stay_on_while_plugged_in"))
        assertTrue(injector.contains("settings put global stay_on_while_plugged_in \$value"))
        assertTrue(injector.contains("fun restoreStayAwakeAfterSession()"))
        assertTrue(injector.contains("svc power stayon true"))
        assertTrue(injector.contains("svc power stayon false"))
        val main = serverApkSource("src/main/java/com/openmirror/server/InjectorMain.kt")
        val disconnect = main.indexOf("UhidInput.disable()")
        val restore = main.indexOf("InputInjector.restoreStayAwakeAfterSession()")
        assertTrue("helper must restore stay-awake on disconnect", restore > disconnect)
    }

    @Test
    fun androidDisconnectPolicyStopsIdleServiceAndOffersStopAction() {
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        assertTrue(mirror.contains("ACTION_STOP_MIRRORING"))
        assertTrue(mirror.contains("scheduleIdleStop()"))
        assertTrue(mirror.contains("STOP_GRACE_MS"))
        assertTrue(mirror.contains("addAction(Notification.Action.Builder(null, \"Stop\""))
        assertTrue(mirror.contains("control unavailable"))

        val lan = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        assertTrue(lan.contains("onDisconnected"))
        assertTrue(lan.contains("setConnectionListener"))
        assertTrue(lan.contains("onTransportClosed()"))
    }

    private fun set(target: Any, name: String, value: Any?) {
        val field = target.javaClass.getDeclaredField(name)
        field.isAccessible = true
        field.set(target, value)
    }
}
