package com.openmirror.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ScannerOverlayLayoutTest {
    @Test
    fun portraitViewfinderIsASquareCenteredWithRoomForGuidance() {
        val width = 1080f
        val height = 1920f
        val density = 3f
        val frame = ScannerOverlayLayout.viewfinder(width, height, density)

        assertEquals(frame.width, frame.height, 0.01f)
        assertEquals(width / 2f, (frame.left + frame.right) / 2f, 1f)
        assertEquals((width - 2f * 24f * density), frame.width, 1f)
        assertTrue(frame.width >= width * 0.6f)
        assertTrue(frame.left >= 0f)
        assertTrue(frame.right <= width)
        assertTrue(frame.top >= 56f * density - 1f)
        assertTrue(height - frame.bottom >= 168f * density - 1f)
    }

    @Test
    fun landscapeAndShortScreensShrinkTheFrameToStayInsideAndAboveThePanel() {
        val landscape = ScannerOverlayLayout.viewfinder(1920f, 1080f, 3f)
        assertEquals(landscape.width, landscape.height, 0.01f)
        assertTrue(landscape.left >= 0f)
        assertTrue(landscape.right <= 1920f)
        assertTrue(landscape.top >= 0f)
        assertTrue(landscape.bottom <= 1080f)
        assertTrue(1080f - landscape.bottom >= 1080f * 0.42f - 1f)

        val tiny = ScannerOverlayLayout.viewfinder(300f, 320f, 1f)
        assertEquals(tiny.width, tiny.height, 0.01f)
        assertTrue(tiny.width > 0f)
        assertTrue(tiny.left >= 0f)
        assertTrue(tiny.right <= 300f)
        assertTrue(tiny.top >= 0f)
        assertTrue(tiny.bottom <= 320f)
    }
}
