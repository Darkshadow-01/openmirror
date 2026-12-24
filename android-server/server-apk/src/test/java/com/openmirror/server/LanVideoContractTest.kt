package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Source contract for the #80 wiring: the shared H264Encoder stays USB-only
 * and untouched, MirrorService fans frames out to the existing USB socket
 * first and the non-blocking LAN pump second, and the QUIC sender remains
 * authorization-gated.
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
        val usbCall = "sock.sendFrame(seq, ts, w, h, keyframe, data)"
        val lanCall = "lan?.offerVideo("
        val usbAt = mirrorService.indexOf(usbCall)
        val lanAt = mirrorService.indexOf(lanCall)
        assertTrue("USB sendFrame call was removed", usbAt >= 0)
        assertTrue("LAN offerVideo call missing", lanAt >= 0)
        assertTrue("USB path must be enqueued before the LAN pump offer", usbAt < lanAt)
        assertTrue(
            "LAN funnels the shared encoder output as an H.264 QuicVideoFrame",
            mirrorService.contains("QuicVideoFrame(") &&
                mirrorService.contains("codec = VIDEO_CODEC_H264"),
        )
    }

    @Test
    fun sharedEncoderHasNoLanCoupling() {
        assertTrue(
            "shared encoder still invokes the existing frame callback",
            encoder.contains("onEncodedFrame?.invoke(seq, ts, codecWidth, codecHeight, isKeyframe, finalData)"),
        )
        assertFalse("encoder must not know about LAN", encoder.contains("QuicLanServer"))
        assertFalse("encoder must not know about LAN video payloads", encoder.contains("LanVideo"))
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
