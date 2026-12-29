package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Source contract for the #80/#100 wiring: MirrorService fans frames out to
 * the USB socket first and the non-blocking LAN pump second, each carrying the
 * encoder's actual negotiated codec, and the QUIC sender stays decoupled from
 * MediaCodec and authorization-gated.
 */
class LanVideoContractTest {

    private val mirrorService by lazy {
        serverApkSource("src/main/java/com/openmirror/server/MirrorService.kt")
    }
    private val encoder by lazy {
        serverApkSource("src/main/java/com/openmirror/server/H264Encoder.kt")
    }
    private val quic by lazy {
        serverApkSource("src/main/java/com/openmirror/server/QuicLanServer.kt")
    }

    @Test
    fun mirrorServiceKeepsUsbPathAndOffersFramesToLan() {
        val usbCall = "sock.sendFrame(seq, ts, w, h, keyframe, data, codec)"
        val lanCall = "lan?.offerVideo("
        val usbAt = mirrorService.indexOf(usbCall)
        val lanAt = mirrorService.indexOf(lanCall)
        assertTrue("USB sendFrame call was removed", usbAt >= 0)
        assertTrue("LAN offerVideo call missing", lanAt >= 0)
        assertTrue("USB path must be enqueued before the LAN pump offer", usbAt < lanAt)
        assertTrue(
            "LAN frames carry the emitting codec (H.264/H.265)",
            mirrorService.contains("QuicVideoFrame(") &&
                mirrorService.contains("codec = codec") &&
                !mirrorService.contains("codec = lanEnc.codec") &&
                !mirrorService.contains("usbEnc.codec)"),
        )
    }

    @Test
    fun sharedEncoderHasNoLanCoupling() {
        assertTrue(
            "shared encoder reports the emitting codec on the frame callback",
            encoder.contains("onEncodedFrame?.invoke(") &&
                encoder.contains("candidate.codec"),
        )
        assertFalse("encoder must not know about LAN", encoder.contains("QuicLanServer"))
        assertFalse("encoder must not know about LAN video payloads", encoder.contains("LanVideo"))
        assertTrue(
            "bitrate changes apply live through MediaCodec parameters",
            encoder.contains("MediaCodec.PARAMETER_KEY_VIDEO_BITRATE"),
        )
        assertTrue(
            "live bitrate/settings validation uses the probed encoder bounds",
            encoder.contains("planVideoSettings(sourceWidth, sourceHeight, settings, effectiveProfiles)"),
        )
        assertFalse("QuicLanServer must not couple to the shared USB encoder", quic.contains("H264Encoder"))
    }

    @Test
    fun lanAbrDrivesOnlyTheSeparateLanEncoder() {
        assertTrue(
            "MirrorService wires LAN ABR to the dedicated LAN encoder",
            mirrorService.contains("lanServer.onBitrateTarget = { kbps -> lanEnc.updateBitrateKbps(kbps) }"),
        )
        assertFalse(
            "USB encoder must never receive LAN ABR updates",
            mirrorService.contains("usbEnc.updateBitrateKbps"),
        )
        assertTrue(
            "MirrorService creates separate USB and LAN H.264 encoders",
            Regex("H264Encoder\\(").findAll(mirrorService).count() >= 2,
        )
        assertTrue(
            "LAN encoder frames feed the LAN pump",
            mirrorService.contains("lanEnc.onEncodedFrame"),
        )
        val usbCallback = mirrorService
            .substringAfter("usbEnc.onEncodedFrame")
            .substringBefore("lanEnc.onEncodedFrame")
        assertFalse("USB callback must not feed LAN video", usbCallback.contains("offerVideo"))
        assertTrue(
            "QuicLanServer exposes a transport-level target callback",
            quic.contains("var onBitrateTarget: ((Int) -> Unit)? = null"),
        )
        assertFalse("QuicLanServer must not touch MediaCodec", quic.contains("MediaCodec"))
    }

    @Test
    fun encoderBitrateUpdatesClampToWireRange() {
        val encoder = H264Encoder(width = 1080, height = 2400)
        assertEquals(ABR_MIN_BITRATE_KBPS, encoder.updateBitrateKbps(0))
        assertEquals(ABR_MIN_BITRATE_KBPS, encoder.updateBitrateKbps(ABR_MIN_BITRATE_KBPS - 1))
        assertEquals(ABR_MAX_BITRATE_KBPS, encoder.updateBitrateKbps(ABR_MAX_BITRATE_KBPS + 1))
        assertEquals(8_000, encoder.updateBitrateKbps(8_000))
    }

    @Test
    fun handshakeReportsVideoCapabilitiesAfterQrProofAckAndNegotiation() {
        val handshake = quic.substringAfter("val offer = qrOffer")
        val qrCall = handshake.indexOf("handleQrPairing(")
        val capsCall = handshake.indexOf("sendVideoCapabilities(session)")
        val sessionInfo = handshake.indexOf("onSessionInfo?.invoke(remote.displayName)")
        assertTrue("QR pairing call missing from handshake", qrCall >= 0)
        assertTrue("video capabilities report missing from handshake", capsCall >= 0)
        assertTrue("video capabilities must wait for QR proof/ack", qrCall < capsCall)
        assertTrue("video capabilities must precede session-info callback", capsCall < sessionInfo)
        assertTrue(
            "video capabilities are withheld until authorization",
            quic.contains("if (!session.isAuthorized()) return false"),
        )
        assertTrue(
            "manual trust resends video capabilities for first pairing",
            quic.contains("sendVideoCapabilities(this)"),
        )
    }

    @Test
    fun lanVideoSettingsDriveOnlyTheLanEncoder() {
        val callback = mirrorService
            .substringAfter("lanServer.onVideoSettings = { settings ->")
            .substringBefore("}")
        assertTrue(
            "LAN video settings must apply to the dedicated LAN encoder",
            callback.contains("lanEnc.applyVideoSettings(settings)"),
        )
        assertFalse(
            "LAN video settings must not retune the USB encoder",
            callback.contains("usbEnc"),
        )
    }

    @Test
    fun quicSenderIsAuthorizedBoundedAndQueued() {
        assertTrue(quic.contains("fun sendVideo(frame: QuicVideoFrame)"))
        assertTrue(quic.contains("fun offerVideo(frame: QuicVideoFrame)"))
        assertTrue(quic.contains("fun canSendChannel(channel: Int)"))
        val send = quic.substringAfter("fun send(channel: Int, frameType: Int, payload: ByteArray): Boolean")
        assertTrue("send must fail closed without authorization", send.contains("if (!authorized) return false"))
        assertTrue("send must fail closed on unnegotiated channels", send.contains("if (!canUse(channel)) return false"))
        assertTrue("LAN video worker is bounded and non-blocking", quic.contains("LanVideoPump"))
    }
}
