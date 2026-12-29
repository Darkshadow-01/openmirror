package com.openmirror.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoEncodingTest {
    @Test
    fun fitEncodeSizeCapsShortSideTo720AndKeepsAspectWithEvenDimensions() {
        assertEquals(720 to 1600, fitEncodeSize(1080, 2400))
        assertEquals(1600 to 720, fitEncodeSize(2400, 1080))
        assertEquals(720 to 1280, fitEncodeSize(1080, 1920))
        assertEquals(480 to 800, fitEncodeSize(480, 800))
        val (w, h) = fitEncodeSize(1441, 3121)
        assertEquals(0, w % 2)
        assertEquals(0, h % 2)
        assertEquals(0, minOf(w, h) % 2)
        assertTrue(minOf(w, h) in 718..720)
    }

    @Test
    fun normalizeAnnexBPreservesOffsetsAndConvertsAvccAndRawNal() {
        val annexB = bytes(0x11, 0, 0, 0, 1, 0x65, 0x22, 0x33)
        assertArrayEquals(
            bytes(0, 0, 0, 1, 0x65, 0x22, 0x33),
            normalizeAnnexB(annexB, 1, 7),
        )
        val avcc = bytes(
            0, 0, 0, 3, 0x67, 0x42, 0x00,
            0, 0, 0, 2, 0x68, 0xCE,
        )
        assertArrayEquals(
            bytes(0, 0, 0, 1, 0x67, 0x42, 0x00, 0, 0, 0, 1, 0x68, 0xCE),
            normalizeAnnexB(avcc),
        )
        assertArrayEquals(
            bytes(0, 0, 0, 1, 0x65, 0x01),
            normalizeAnnexB(bytes(0x65, 0x01)),
        )
        assertArrayEquals(ByteArray(0), normalizeAnnexB(ByteArray(0)))
    }

    @Test
    fun mergeCodecConfigNormalizesSpsAndPps() {
        val sps = bytes(0x67, 0x42, 0x00, 0x1E)
        val pps = bytes(0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80)
        assertArrayEquals(
            bytes(0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E, 0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80),
            mergeCodecConfig(sps, pps),
        )
    }

    @Test
    fun detectsIdrNalButNotNonIdr() {
        assertTrue(containsIdrFrame(bytes(0, 0, 0, 1, 0x65, 0x88)))
        assertTrue(containsIdrFrame(bytes(0, 0, 1, 0x45, 0x88)))
        assertFalse(containsIdrFrame(bytes(0, 0, 0, 1, 0x41, 0x9A)))
        assertFalse(containsIdrFrame(bytes(0, 0, 0, 1, 0x67, 0x42)))
    }

    private fun bytes(vararg values: Int): ByteArray = ByteArray(values.size) { values[it].toByte() }
}
