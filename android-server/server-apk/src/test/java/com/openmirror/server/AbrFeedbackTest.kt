package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import tech.kwik.core.QuicConnection

class AbrFeedbackTest {

    private fun recordingController(
        maxKbps: Int = ABR_MAX_BITRATE_KBPS,
    ): Pair<AbrRateController, MutableList<Int>> {
        val applied = mutableListOf<Int>()
        val controller = AbrRateController(maxKbps = maxKbps) { applied += it }
        return controller to applied
    }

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

        val (controller, applied) = recordingController(12_000)
        assertTrue(controller.applyFeedback(decodeAbrFeedback(encoded)!!))
        assertEquals(12_000, controller.targetKbps)
        assertEquals(listOf(12_000), applied)

        // Floor clamp and ceiling bounds stay within the wire range.
        val low = AbrFeedback(8, 0, 0, ABR_MIN_BITRATE_KBPS)
        assertTrue(controller.applyFeedback(low))
        assertEquals(ABR_MIN_BITRATE_KBPS, controller.targetKbps)
        assertEquals(listOf(12_000, ABR_MIN_BITRATE_KBPS), applied)
    }

    @Test
    fun malformedFeedbackIsRejectedFailClosed() {
        val valid = AbrFeedback(1, 10_000, 1_000, 16_000)
        val bytes = encodeAbrFeedback(valid)!!
        assertNotNull(decodeAbrFeedback(bytes))

        assertNull(decodeAbrFeedback(bytes.copyOfRange(0, bytes.size - 1)))
        assertNull(decodeAbrFeedback(bytes + byteArrayOf(0)))
        assertNull(decodeAbrFeedback(ByteArray(0)))

        // Malformed/oversized payloads never reach the encoder.
        val (controller, applied) = recordingController()
        assertFalse(
            controller.applyFeedback(valid.copy(decodeP50Us = ABR_MAX_DECODE_P50_US + 1))
        )
        assertTrue(applied.isEmpty())
        assertEquals(ABR_START_KBPS, controller.targetKbps)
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

        val (controller, applied) = recordingController()
        assertFalse(controller.applyFeedback(valid.copy(targetBitrateKbps = ABR_MAX_BITRATE_KBPS + 1)))
        assertFalse(controller.applyFeedback(valid.copy(targetBitrateKbps = 0)))
        assertFalse(controller.applyFeedback(valid.copy(rttUs = ABR_MAX_RTT_US + 1)))
        assertTrue(applied.isEmpty())
        assertEquals(ABR_START_KBPS, controller.targetKbps)
    }

    @Test
    fun feedbackFollowsDesktopTargetWithoutLocalAdaptation() {
        val (controller, applied) = recordingController()

        // Congested telemetry alone never changes the rate; the desktop target
        // is the only input to the applied rate.
        val congested = AbrFeedback(
            seq = 0,
            rttUs = 250_000,
            decodeP50Us = 20_000,
            targetBitrateKbps = ABR_START_KBPS,
        )
        assertTrue(controller.applyFeedback(congested))
        assertEquals(ABR_START_KBPS, controller.targetKbps)
        assertEquals(listOf(ABR_START_KBPS), applied)

        // A lower desktop target applies immediately.
        assertTrue(controller.applyFeedback(AbrFeedback(1, 10_000, 1_000, 6_000)))
        assertEquals(6_000, controller.targetKbps)

        // A higher desktop target applies immediately, with no local step/streak.
        assertTrue(controller.applyFeedback(AbrFeedback(2, 10_000, 1_000, 16_000)))
        assertEquals(16_000, controller.targetKbps)
        assertEquals(16_000, applied.last())

        // Replayed or duplicate seq is rejected and applies nothing.
        val appliedCount = applied.size
        assertFalse(controller.applyFeedback(AbrFeedback(2, 10_000, 1_000, 4_000)))
        assertFalse(controller.applyFeedback(AbrFeedback(0, 10_000, 1_000, 4_000)))
        assertEquals(appliedCount, applied.size)
        assertEquals(16_000, controller.targetKbps)

        // Desktop target still clamps to the configured ceiling.
        val (clamped, clampedApplied) = recordingController(maxKbps = 12_000)
        assertTrue(clamped.applyFeedback(AbrFeedback(0, 10_000, 1_000, 20_000)))
        assertEquals(12_000, clamped.targetKbps)
        assertEquals(listOf(12_000), clampedApplied)
    }

    @Test
    fun resetClearsReplayGuardAndRestoresDefaultTarget() {
        val (controller, applied) = recordingController()
        assertTrue(controller.applyFeedback(AbrFeedback(5, 10_000, 1_000, 6_000)))
        assertEquals(6_000, controller.targetKbps)
        assertFalse(controller.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))

        controller.reset()
        assertEquals(ABR_START_KBPS, controller.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS), applied)
        assertTrue(controller.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(8_000, controller.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS, 8_000), applied)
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

        // First authorization starts a fresh ABR session.
        session.setAuthorized(true)
        assertTrue(session.isAuthorized())
        assertEquals(ABR_START_KBPS, server.abr.targetKbps)
        assertEquals(listOf(6_000, ABR_START_KBPS), applied)
        assertTrue(server.abr.applyFeedback(AbrFeedback(0, 10_000, 1_000, 8_000)))
        assertEquals(8_000, server.abr.targetKbps)

        // Re-authorizing without dropping does not reset; false -> true does.
        session.setAuthorized(true)
        assertEquals(8_000, server.abr.targetKbps)
        session.setAuthorized(false)
        assertEquals(8_000, server.abr.targetKbps)
        session.setAuthorized(true)
        assertEquals(ABR_START_KBPS, server.abr.targetKbps)
    }
}
