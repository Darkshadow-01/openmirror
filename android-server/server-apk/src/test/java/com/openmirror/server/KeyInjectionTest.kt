package com.openmirror.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class KeyInjectionTest {

    @Test
    fun repeatCountIncrementsForConsecutiveDownsOfSameKey() {
        val tracker = KeyRepeatTracker()
        assertEquals(0, tracker.onKeyEvent(29, 0))
        assertEquals(1, tracker.onKeyEvent(29, 0))
        assertEquals(2, tracker.onKeyEvent(29, 0))
        assertEquals(0, tracker.onKeyEvent(29, 1))
        assertEquals("fresh down after up", 0, tracker.onKeyEvent(29, 0))
        assertEquals(1, tracker.onKeyEvent(29, 0))
        assertEquals("different key resets", 0, tracker.onKeyEvent(30, 0))
        assertEquals("returning key restarts", 0, tracker.onKeyEvent(29, 0))
        assertEquals("unmatched up keeps tracker", 0, tracker.onKeyEvent(30, 1))
        assertEquals(1, tracker.onKeyEvent(29, 0))
    }

    @Test
    fun modifierMaskAcceptsOnlyAndroidMetaStateBits() {
        assertTrue(isValidKeyModifierState(0))
        for (bit in listOf(
            0x1, 0x2, 0x4, 0x8,
            0x10, 0x20, 0x40, 0x80,
            0x1000, 0x2000, 0x4000,
            0x10000, 0x20000, 0x40000,
            0x100000, 0x200000, 0x400000,
        )) {
            assertTrue("expected valid meta bit $bit", isValidKeyModifierState(bit))
        }
        assertTrue(isValidKeyModifierState(0x1 or 0x1000 or 0x10000))
        assertFalse("bit above mask", isValidKeyModifierState(0x1000000))
        assertFalse("synthetic locked bit", isValidKeyModifierState(0x200))
        assertFalse("selecting bit", isValidKeyModifierState(0x800))
        assertFalse("negative value", isValidKeyModifierState(-1))
    }
}
