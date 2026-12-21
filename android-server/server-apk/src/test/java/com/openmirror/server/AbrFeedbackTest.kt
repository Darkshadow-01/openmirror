package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AbrFeedbackTest {

    @Test
    fun validFeedbackRoundTripsAndClampsToConfiguredCeiling() {
        val feedback = AbrFeedback(
            seq = 7,
            rttUs = ABR_RTT_HEALTHY_US,
            decodeP50Us = ABR_DECODE_HEALTHY_US,
            targetBitrateKbps = 20_000,
        )
        val encoded = encodeAbrFeedback(feedback)
        assertNotNull(encoded)
        assertEquals(feedback, decodeAbrFeedback(encoded!!))

        val applied = mutableListOf<Int>()
        val controller = AbrRateController(maxKbps = 12_000) { applied += it }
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
        val applied = mutableListOf<Int>()
        val controller = AbrRateController { applied += it }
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

        val applied = mutableListOf<Int>()
        val controller = AbrRateController { applied += it }
        assertFalse(controller.applyFeedback(valid.copy(targetBitrateKbps = ABR_MAX_BITRATE_KBPS + 1)))
        assertFalse(controller.applyFeedback(valid.copy(targetBitrateKbps = 0)))
        assertFalse(controller.applyFeedback(valid.copy(rttUs = ABR_MAX_RTT_US + 1)))
        assertTrue(applied.isEmpty())
        assertEquals(ABR_START_KBPS, controller.targetKbps)
    }

    @Test
    fun feedbackAdaptsRateDownOnCongestionAndUpOnHealthyTelemetry() {
        val applied = mutableListOf<Int>()
        val controller = AbrRateController { applied += it }

        // Congestion telemetry reduces immediately even if the desktop target
        // has not yet dropped.
        val congested = AbrFeedback(
            seq = 0,
            rttUs = ABR_RTT_CONGESTED_US + 1,
            decodeP50Us = ABR_DECODE_CONGESTED_US + 1,
            targetBitrateKbps = 16_000,
        )
        assertTrue(controller.applyFeedback(congested))
        assertEquals(12_000, controller.targetKbps)
        assertTrue(controller.targetKbps < ABR_START_KBPS)

        // A lower desktop target (e.g. queue pressure) applies immediately.
        assertTrue(controller.applyFeedback(AbrFeedback(1, 10_000, 1_000, 6_000)))
        assertEquals(6_000, controller.targetKbps)

        // Healthy telemetry climbs back up toward the desktop target, one
        // bounded step per feedback, never exceeding the target.
        val healthy = AbrFeedback(
            seq = 2,
            rttUs = ABR_RTT_HEALTHY_US,
            decodeP50Us = ABR_DECODE_HEALTHY_US,
            targetBitrateKbps = 16_000,
        )
        assertTrue(controller.applyFeedback(healthy))
        assertEquals(6_600, controller.targetKbps)
        for (i in 3..20) {
            assertTrue(controller.applyFeedback(healthy.copy(seq = i.toLong())))
        }
        assertEquals(16_000, controller.targetKbps)
        assertTrue(controller.targetKbps > 6_000)
        assertEquals(controller.targetKbps, applied.last())
    }
}
