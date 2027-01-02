package com.openmirror.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

class LuminanceRotationTest {
    // Input 2x3: [a b / c d / e f]
    private val input = byteArrayOf(1, 2, 3, 4, 5, 6)

    @Test
    fun rotatesClockwiseForCameraOrientation() {
        val r0 = rotateLuminanceClockwise(input, 2, 3, 0)
        assertEquals(2, r0.width)
        assertEquals(3, r0.height)
        assertArrayEquals(input, r0.data)

        // [e c a / f d b]
        val r90 = rotateLuminanceClockwise(input, 2, 3, 90)
        assertEquals(3, r90.width)
        assertEquals(2, r90.height)
        assertArrayEquals(byteArrayOf(5, 3, 1, 6, 4, 2), r90.data)

        // [f e / d c / b a]
        val r180 = rotateLuminanceClockwise(input, 2, 3, 180)
        assertEquals(2, r180.width)
        assertEquals(3, r180.height)
        assertArrayEquals(byteArrayOf(6, 5, 4, 3, 2, 1), r180.data)

        // [b d f / a c e]
        val r270 = rotateLuminanceClockwise(input, 2, 3, 270)
        assertEquals(3, r270.width)
        assertEquals(2, r270.height)
        assertArrayEquals(byteArrayOf(2, 4, 6, 1, 3, 5), r270.data)
    }
}
