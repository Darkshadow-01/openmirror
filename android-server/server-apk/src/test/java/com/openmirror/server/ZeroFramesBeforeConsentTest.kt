package com.openmirror.server

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.QuicConnection
import java.io.ByteArrayOutputStream
import java.net.Socket

/**
 * P0-2b: no video or audio frame may leave Android before the user explicitly
 * trusts the desktop, on either transport.
 */
class ZeroFramesBeforeConsentTest {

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

    @Test
    fun usbDropsVideoAndAudioUntilDeviceTrustsDesktop() {
        val store = FakeStore()
        val trust = DesktopTrust(store)
        val server = SocketServer(trust = trust, audioAvailable = true)
        val socket = Socket()
        try {
            set(server, "currentPeerPubKey", peer)
            set(server, "clientSocket", socket)
            // A pinned peer is still unauthorized on this connection until the
            // handshake sets controlAuthorized; the explicit confirmation path
            // sets it only after the on-device Trust action.
            trust.trust(peer)

            server.sendFrame(1, 1, 4, 4, true, byteArrayOf(1, 2, 3))
            assertFalse(
                server.sendAudio(
                    AudioFrame(1, 1, 48_000, 1, byteArrayOf(1, 2, 3))
                )
            )
            assertTrue(
                "zero video/audio frames may be queued before device consent",
                (field(server, "writeQueue") as Collection<*>).isEmpty(),
            )

            assertFalse(server.localAllows(CAPABILITY_VIDEO))
            assertFalse(server.localAllows(CAPABILITY_AUDIO))

            set(server, "controlAuthorized", true)
            assertTrue(server.localAllows(CAPABILITY_VIDEO))
            assertFalse(server.localAllows(CAPABILITY_AUDIO))
            trust.setPermissions(KNOWN_CAPABILITIES)
            assertTrue(server.localAllows(CAPABILITY_AUDIO))
        } finally {
            socket.close()
        }
    }

    @Test
    fun lanDropsVideoAndAudioUntilSessionIsAuthorized() {
        val trust = DesktopTrust(FakeStore())
        trust.trust(peer)
        trust.setPermissions(KNOWN_CAPABILITIES)
        val server = QuicLanServer(trust = trust)
        val connection = java.lang.reflect.Proxy.newProxyInstance(
            QuicConnection::class.java.classLoader,
            arrayOf(QuicConnection::class.java),
        ) { _, _, _ -> null } as QuicConnection
        val session = server.Session(connection).also {
            it.installKeys(peer, secret)
            it.setCapabilities(KNOWN_CAPABILITIES)
        }
        val out = ByteArrayOutputStream()
        assertTrue(session.attachWriter(LanChannel.VIDEO) { bytes -> out.write(bytes); true })
        assertTrue(session.attachWriter(LanChannel.AUDIO) { bytes -> out.write(bytes); true })

        val frame = QuicVideoFrame(
            seq = 1,
            timestampUs = 1,
            codec = VIDEO_CODEC_H264,
            isKeyframe = true,
            width = 4,
            height = 4,
            data = byteArrayOf(1, 2, 3),
        )
        assertFalse(session.sendVideo(frame))
        assertFalse(session.send(LanChannel.AUDIO, FRAME_TYPE_AUDIO, byteArrayOf(1, 2, 3)))
        assertTrue("zero LAN media bytes may be written before consent", out.size() == 0)

        session.setAuthorized(true)
        assertTrue(session.sendVideo(frame))
        assertTrue(session.send(LanChannel.AUDIO, FRAME_TYPE_AUDIO, byteArrayOf(1, 2, 3)))
        assertTrue(out.size() > 0)
    }

    @Test
    fun keyframesAreRequestedOnlyAfterDeviceTrust() {
        val mirror = serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
        assertTrue(mirror.contains("if (trusted) usbEnc.requestKeyFrame()"))
        assertTrue(mirror.contains("if (usbTrusted) encoder?.requestKeyFrame()"))
        val socket = serverApkSource("src/main/java/com/openmirror/server/SocketServer.kt")
        assertTrue(socket.contains("if (trust == null) return KNOWN_CAPABILITIES and capability != 0"))
        assertTrue(socket.contains("if (!controlAuthorized) return false"))
    }

    private fun field(target: Any, name: String): Any? =
        target.javaClass.getDeclaredField(name).also { it.isAccessible = true }.get(target)

    private fun set(target: Any, name: String, value: Any?) {
        val field = target.javaClass.getDeclaredField(name)
        field.isAccessible = true
        field.set(target, value)
    }
}
