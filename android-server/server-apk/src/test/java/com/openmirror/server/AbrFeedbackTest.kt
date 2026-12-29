package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.QuicConnection

class AbrFeedbackTest {

    private fun controller(
        maxKbps: Int = ABR_MAX_BITRATE_KBPS,
        apply: (Int) -> Unit = {},
    ): AbrRateController =
        AbrRateController(maxKbps = maxKbps, apply = apply)

    @Test
    fun validFeedbackRoundTripsAndClampsToConfiguredCeiling() {
        val feedback = AbrFeedback(
            seq = 7,
            rttUs = 10_000,
            decodeP50Us = 1_000,
            targetBitrateKbps = 20_000,
        )
        val encoded = encodeAbrFeedback(feedback)
        assertNotNull(encoded)
        assertEquals(feedback, decodeAbrFeedback(encoded!!))

        val c = controller(12_000)
        assertTrue(c.applyFeedback(decodeAbrFeedback(encoded)!!))
        assertEquals(12_000, c.targetKbps)

        // Floor clamp and ceiling bounds stay within the wire range.
        val low = AbrFeedback(8, 0, 0, ABR_MIN_BITRATE_KBPS)
        assertTrue(c.applyFeedback(low))
        assertEquals(ABR_MIN_BITRATE_KBPS, c.targetKbps)
    }

    @Test
    fun malformedFeedbackIsRejectedFailClosed() {
        val valid = AbrFeedback(1, 10_000, 1_000, 16_000)
        val bytes = encodeAbrFeedback(valid)!!
        assertNotNull(decodeAbrFeedback(bytes))

        assertNull(decodeAbrFeedback(bytes.copyOfRange(0, bytes.size - 1)))
        assertNull(decodeAbrFeedback(bytes + byteArrayOf(0)))
        assertNull(decodeAbrFeedback(ByteArray(0)))

        // Malformed/oversized payloads never change the target.
        val c = controller()
        assertFalse(
            c.applyFeedback(valid.copy(decodeP50Us = ABR_MAX_DECODE_P50_US + 1))
        )
        assertEquals(ABR_START_KBPS, c.targetKbps)
    }

    @Test
    fun outOfRangeFeedbackIsRejectedFailClosed() {
        assertNull(encodeAbrFeedback(AbrFeedback(0, 0, 0, ABR_MIN_BITRATE_KBPS - 1)))
        assertNull(encodeAbrFeedback(AbrFeedback(0, 0, 0, ABR_MAX_BITRATE_KBPS + 1)))
        assertNull(encodeAbrFeedback(AbrFeedback(0, -1, 0, 16_000)))
        assertNull(encodeAbrFeedback(AbrFeedback(0, ABR_MAX_RTT_US + 1, 0, 16_000)))
        assertNull(encodeAbrFeedback(AbrFeedback(0, 0, ABR_MAX_DECODE_P50_US + 1, 16_000)))

        val valid = AbrFeedback(1, 10_000, 1_000, 16_000)
        val bytes = encodeAbrFeedback(valid)!!
        // Patch target_bitrate_kbps (last 4 bytes, little-endian) out of range.
        fun withTarget(raw: ByteArray, target: Int): ByteArray =
            raw.copyOf().also {
                java.nio.ByteBuffer.wrap(it, it.size - 4, 4)
                    .order(java.nio.ByteOrder.LITTLE_ENDIAN)
                    .putInt(target)
            }
        assertNull(decodeAbrFeedback(withTarget(bytes, ABR_MAX_BITRATE_KBPS + 1)))
        assertNull(decodeAbrFeedback(withTarget(bytes, ABR_MIN_BITRATE_KBPS - 1)))

        val c = controller()
        assertFalse(c.applyFeedback(valid.copy(targetBitrateKbps = ABR_MAX_BITRATE_KBPS + 1)))
        assertFalse(c.applyFeedback(valid.copy(targetBitrateKbps = 0)))
        assertFalse(c.applyFeedback(valid.copy(rttUs = ABR_MAX_RTT_US + 1)))
        assertEquals(ABR_START_KBPS, c.targetKbps)
    }

    @Test
    fun feedbackFollowsDesktopTargetWithoutLocalAdaptation() {
        val c = controller()

        // Congested telemetry alone never changes the rate; the desktop target
        // is the only input to the tracked rate.
        val congested = AbrFeedback(
            seq = 0,
            rttUs = 250_000,
            decodeP50Us = 20_000,
            targetBitrateKbps = ABR_START_KBPS,
        )
        assertTrue(c.applyFeedback(congested))
        assertEquals(ABR_START_KBPS, c.targetKbps)

        // A lower desktop target applies immediately.
        assertTrue(c.applyFeedback(AbrFeedback(1, 10_000, 1_000, 6_000)))
        assertEquals(6_000, c.targetKbps)

        // A higher desktop target applies immediately, with no local step/streak.
        assertTrue(c.applyFeedback(AbrFeedback(2, 10_000, 1_000, 16_000)))
        assertEquals(16_000, c.targetKbps)

        // Replayed or duplicate seq is rejected and changes nothing.
        assertFalse(c.applyFeedback(AbrFeedback(2, 10_000, 1_000, 4_000)))
        assertFalse(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 4_000)))
        assertEquals(16_000, c.targetKbps)

        // Desktop target still clamps to the configured ceiling.
        val clamped = controller(maxKbps = 12_000)
        assertTrue(clamped.applyFeedback(AbrFeedback(0, 10_000, 1_000, 20_000)))
        assertEquals(12_000, clamped.targetKbps)
    }

    @Test
    fun acceptedFeedbackDrivesEncoderAndInvalidOrReplayedFeedbackDoesNot() {
        val applied = mutableListOf<Int>()
        val c = controller { applied += it }

        assertTrue(c.applyFeedback(AbrFeedback(5, 10_000, 1_000, 8_000)))
        assertEquals(listOf(8_000), applied)

        assertFalse(c.applyFeedback(AbrFeedback(5, 10_000, 1_000, 4_000)))
        assertFalse(c.applyFeedback(AbrFeedback(4, 10_000, 1_000, 4_000)))
        assertFalse(c.applyFeedback(AbrFeedback(6, ABR_MAX_RTT_US + 1, 1_000, 4_000)))
        assertFalse(c.applyFeedback(AbrFeedback(6, 10_000, ABR_MAX_DECODE_P50_US + 1, 4_000)))
        assertFalse(c.applyFeedback(AbrFeedback(6, 10_000, 1_000, ABR_MAX_BITRATE_KBPS + 1)))
        assertFalse(c.applyFeedback(AbrFeedback(6, 10_000, 1_000, ABR_MIN_BITRATE_KBPS - 1)))
        assertEquals(8_000, c.targetKbps)
        assertEquals(listOf(8_000), applied)

        // A rejected sequence does not advance the replay guard.
        assertTrue(c.applyFeedback(AbrFeedback(6, 10_000, 1_500, 9_000)))
        assertEquals(9_000, c.targetKbps)
        assertEquals(listOf(8_000, 9_000), applied)
    }

    @Test
    fun ceilingChangesClampTargetAndReapplyToEncoder() {
        val applied = mutableListOf<Int>()
        val c = controller(maxKbps = 25_000) { applied += it }

        assertTrue(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 20_000)))
        assertEquals(20_000, c.targetKbps)
        assertEquals(25_000, c.maxKbps)
        assertEquals(listOf(20_000), applied)

        c.setMaxKbps(12_000)
        assertEquals(12_000, c.maxKbps)
        assertEquals(12_000, c.targetKbps)
        assertEquals(listOf(20_000, 12_000), applied)

        c.setMaxKbps(8_000)
        assertEquals(8_000, c.targetKbps)
        assertTrue(c.applyFeedback(AbrFeedback(1, 10_000, 1_000, 15_000)))
        assertEquals(8_000, c.targetKbps)
        assertEquals(8_000, applied.last())

        c.setMaxKbps(99_999)
        assertEquals(ABR_MAX_BITRATE_KBPS, c.maxKbps)
        assertEquals(8_000, c.targetKbps)

        c.setMaxKbps(0)
        assertEquals(ABR_MIN_BITRATE_KBPS, c.maxKbps)
        assertEquals(ABR_MIN_BITRATE_KBPS, c.targetKbps)
        assertEquals(ABR_MIN_BITRATE_KBPS, applied.last())
    }

    @Test
    fun resetRestoresClampedStartTargetAndReappliesToEncoder() {
        val applied = mutableListOf<Int>()
        val c = controller(maxKbps = 12_000) { applied += it }

        assertTrue(c.applyFeedback(AbrFeedback(5, 10_000, 1_000, 6_000)))
        assertFalse(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(listOf(6_000), applied)

        c.reset()
        assertEquals(12_000, c.targetKbps)
        assertEquals(listOf(6_000, 12_000), applied)
        assertTrue(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(8_000, c.targetKbps)
        assertEquals(listOf(6_000, 12_000, 8_000), applied)
    }

    @Test
    fun resetClearsReplayGuardAndRestoresDefaultTarget() {
        val c = controller()
        assertTrue(c.applyFeedback(AbrFeedback(5, 10_000, 1_000, 6_000)))
        assertEquals(6_000, c.targetKbps)
        assertFalse(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))

        c.reset()
        assertEquals(ABR_START_KBPS, c.targetKbps)
        assertTrue(c.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(8_000, c.targetKbps)
    }

    @Test
    fun sessionAuthorizationResetsAbrOnce() {
        val server = QuicLanServer()
        val applied = mutableListOf<Int>()
        server.onBitrateTarget = { applied += it }
        val connection = java.lang.reflect.Proxy.newProxyInstance(
            QuicConnection::class.java.classLoader,
            arrayOf(QuicConnection::class.java),
        ) { _, _, _ -> null } as QuicConnection
        val session = server.Session(connection)

        assertTrue(server.abr.applyFeedback(AbrFeedback(5, 10_000, 1_000, 6_000)))
        assertFalse(server.abr.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(6_000, server.abr.targetKbps)
        assertEquals(listOf(6_000), applied)

        // First authorization starts a fresh ABR session and resyncs the encoder.
        session.setAuthorized(true)
        assertTrue(session.isAuthorized())
        assertEquals(ABR_START_KBPS, server.abr.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS), applied)
        assertTrue(server.abr.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(8_000, server.abr.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS, 8_000), applied)

        // Re-authorizing without dropping does not reset; false -> true does.
        session.setAuthorized(true)
        assertEquals(8_000, server.abr.targetKbps)
        assertEquals(3, applied.size)
        session.setAuthorized(false)
        assertEquals(8_000, server.abr.targetKbps)
        assertEquals(3, applied.size)
        session.setAuthorized(true)
        assertEquals(ABR_START_KBPS, server.abr.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS, 8_000, ABR_START_KBPS), applied)
    }
}
