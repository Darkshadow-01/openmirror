package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.QuicConnection

/** #92: Android rejects/stops channels disabled by persisted device switches. */
class DevicePermissionsTest {

    private class FakeStore : DesktopTrust.TrustStore {
        private var pinned: ByteArray? = null
        private var mask: Int = DesktopTrust.DEFAULT_PERMISSIONS
        override fun getTrustedPubKey(): ByteArray? = pinned
        override fun trust(pubKey: ByteArray) { pinned = pubKey.copyOf() }
        override fun forget() { pinned = null }
        override fun getPermissionsMask(): Int = mask
        override fun setPermissionsMask(mask: Int) { this.mask = mask }
    }

    private val peer = ByteArray(32) { (it + 1).toByte() }
    private val secret = ByteArray(32) { (it + 33).toByte() }
    private val channels = intArrayOf(
        LanChannel.VIDEO,
        LanChannel.AUDIO,
        LanChannel.CONTROL,
        LanChannel.CLIPBOARD,
        LanChannel.NOTIFICATIONS,
        LanChannel.FILE_TRANSFER,
    )
    private val capabilityByChannel = mapOf(
        LanChannel.VIDEO to CAPABILITY_VIDEO,
        LanChannel.AUDIO to CAPABILITY_AUDIO,
        LanChannel.CONTROL to CAPABILITY_CONTROL,
        LanChannel.CLIPBOARD to CAPABILITY_CLIPBOARD,
        LanChannel.NOTIFICATIONS to CAPABILITY_NOTIFICATIONS,
        LanChannel.FILE_TRANSFER to CAPABILITY_FILE_TRANSFER,
    )

    private fun session(server: QuicLanServer): QuicLanServer.Session {
        val connection = java.lang.reflect.Proxy.newProxyInstance(
            QuicConnection::class.java.classLoader,
            arrayOf(QuicConnection::class.java),
        ) { _, _, _ -> null } as QuicConnection
        return server.Session(connection).also {
            it.installKeys(peer, secret)
            it.setCapabilities(KNOWN_CAPABILITIES)
            it.setAuthorized(true)
            for (channel in channels) it.attachWriter(channel) { true }
        }
    }

    private fun assertChannels(session: QuicLanServer.Session, allowed: Set<Int>) {
        for (channel in channels) {
            val expected = capabilityByChannel.getValue(channel) in allowed
            assertTrue(
                "send channel $channel expected=$expected",
                session.send(channel, 0x03, byteArrayOf(1)) == expected,
            )
            assertTrue(
                "inbound channel $channel expected=$expected",
                session.inboundAllowed(channel) == expected,
            )
        }
    }

    @Test
    fun lanSessionDefaultsAllowVideoAndControlOnly() {
        val store = FakeStore()
        val trust = DesktopTrust(store)
        trust.trust(peer)
        val session = session(QuicLanServer(trust = trust))
        assertChannels(
            session,
            setOf(CAPABILITY_VIDEO, CAPABILITY_CONTROL),
        )
        assertTrue(session.canSendChannel(LanChannel.VIDEO))
        assertFalse(session.canSendChannel(LanChannel.CLIPBOARD))
    }

    @Test
    fun lanSessionHonorsUpdatedSwitchesAndRejectsDisabledChannels() {
        val store = FakeStore()
        val trust = DesktopTrust(store)
        trust.trust(peer)
        val session = session(QuicLanServer(trust = trust))

        trust.setPermissions(KNOWN_CAPABILITIES)
        assertChannels(session, capabilityByChannel.values.toSet())
        assertTrue(session.canSendChannel(LanChannel.CLIPBOARD))

        trust.setPermissions(CAPABILITY_VIDEO)
        assertChannels(session, setOf(CAPABILITY_VIDEO))
        assertTrue(session.canSendChannel(LanChannel.VIDEO))
        assertFalse(session.canSendChannel(LanChannel.CONTROL))
        assertFalse(session.send(LanChannel.AUDIO, 0x04, byteArrayOf(1)))
    }

    @Test
    fun usbInboundGateHonorsPersistedSwitches() {
        val store = FakeStore()
        val trust = DesktopTrust(store)
        trust.trust(peer)
        val server = SocketServer(trust = trust)
        set(server, "currentPeerPubKey", peer)
        set(server, "controlAuthorized", true)

        assertTrue(server.inboundAllows(CAPABILITY_CONTROL))
        assertTrue(server.inboundAllows(CAPABILITY_VIDEO))
        assertFalse(server.inboundAllows(CAPABILITY_CLIPBOARD))
        assertFalse(server.inboundAllows(CAPABILITY_NOTIFICATIONS))
        assertFalse(server.inboundAllows(CAPABILITY_FILE_TRANSFER))
        assertFalse(server.inboundAllows(CAPABILITY_AUDIO))

        trust.setPermissions(KNOWN_CAPABILITIES)
        assertTrue(server.inboundAllows(CAPABILITY_CLIPBOARD))
        assertTrue(server.inboundAllows(CAPABILITY_AUDIO))

        trust.setPermissions(CAPABILITY_VIDEO)
        assertFalse(server.inboundAllows(CAPABILITY_CONTROL))
        assertFalse(server.inboundAllows(CAPABILITY_CLIPBOARD))
    }

    @Test
    fun usbPathsGateControlRekeyVideoAndAudioBySwitches() {
        val socket = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
        assertTrue(socket.contains("Rotate refused: control disabled for this desktop"))
        assertTrue(socket.contains("Rekey refused: control disabled for this desktop"))
        assertTrue(socket.contains("if (!localAllows(CAPABILITY_VIDEO)) return"))
        assertTrue(socket.contains("if (!localAllows(CAPABILITY_AUDIO)) return false"))
        assertTrue(socket.contains("else -> DesktopTrust.DEFAULT_PERMISSIONS"))
        val lan = serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
        assertTrue(lan.contains("if (trust?.isTrusted(peerPub) == true)"))
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        assertTrue(mirror.contains("trustStore.permissions()"))
    }

    private fun set(target: Any, name: String, value: Any?) {
        val field = target.javaClass.getDeclaredField(name)
        field.isAccessible = true
        field.set(target, value)
    }
}
